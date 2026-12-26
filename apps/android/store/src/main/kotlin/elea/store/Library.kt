package elea.store

import androidx.sqlite.SQLiteConnection
import androidx.sqlite.SQLiteException
import elea.core.ApiClient
import elea.core.ApiException
import elea.core.PhotoEdit
import elea.core.PhotoSize
import elea.media.BUFFER
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.async
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.flow.onStart
import kotlinx.coroutines.flow.transform
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import okhttp3.Call
import okhttp3.Request
import okio.Buffer
import okio.BufferedSource
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.time.LocalDate
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicLong
import kotlin.time.Duration
import kotlin.time.Duration.Companion.milliseconds
import kotlin.time.Duration.Companion.seconds
import kotlin.time.TimeSource

/** Why the library is not up to date. */
public enum class Problem {
    /** The server cannot be reached. */
    OFFLINE,

    /** The server, or something in its place, answers but not as it should. */
    SERVER,

    /** The phone cannot keep what arrived, most likely because it is full. */
    STORAGE,
}

/** Where the library stands with the server. */
public data class SyncStatus(
    val syncing: Boolean = false,
    /** Whether everything the server has arrived at least once; until then the timeline is still filling. */
    val complete: Boolean = false,
    /** What went wrong last, until something works again. */
    val problem: Problem? = null,
    /** The server signed this device out. Nothing is synced or sent any more; what the store holds stays. */
    val signedOut: Boolean = false,
    /** Changes that have not reached the server yet. */
    val waiting: Int = 0,
)

/** A file from the server, and what it is if the server knows. */
public class SavedFile(
    public val file: File,
    public val mimeType: String?,
)

/** The phone cannot keep a file, most likely because it is full. */
public class NoRoom(
    cause: IOException,
) : Exception(cause)

/**
 * What a signed-in user sees of the server, kept on the phone. The interface reads only from here; [follow] keeps it
 * up to date.
 */
public class Library private constructor(
    public val userId: String,
    private val database: Database,
    private val media: MediaCache,
    private val api: ApiClient,
    private val painter: EditPainter,
    /** Where files of the library itself lie. */
    directory: File,
    /** Where files lie that are handed to other apps. They are gone when the user is. */
    public val shared: File,
) : AutoCloseable {
    private val mirror = Mirror(database)
    private val changes = Changes(database)
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    /** Counts what changed in the store, for those who read from it. */
    private val revision = MutableStateFlow(0L)

    /**
     * Counts what changed only of people and faces. While the server looks for faces, that changes all the time, and
     * whoever shows no people need not read a large timeline again for it.
     */
    private val peopleRevision = MutableStateFlow(0L)
    private val mutableStatus =
        MutableStateFlow(SyncStatus(complete = mirror.isComplete(), waiting = changes.waiting()))

    public val status: StateFlow<SyncStatus> = mutableStatus.asStateFlow()

    private val outbox = Channel<Unit>(Channel.CONFLATED)

    /** Asks for albums that were read before to be read again if they are outdated. */
    private val outdated = Channel<Unit>(Channel.CONFLATED)

    /** One for each album, so that what is in it is read once at a time. */
    private val readings = ConcurrentHashMap<String, Mutex>()

    /** The albums that are open, which [reading] keeps up to date. */
    private val openAlbums = ConcurrentHashMap.newKeySet<String>()

    private val refusals = Refusals(directory.resolve("refusals.json"), scope)

    /** Changes that were undone, each told once, to whoever listens then, also when that was before the app was closed. */
    public val refused: Flow<RefusedChange> = refusals.told

    private val mutableCopied = MutableStateFlow<String?>(null)

    /**
     * Light and colour copied from a photo, as [AssetEdit.colour]. They are gone with this library when the user signs
     * out, as somebody else may sign in next.
     */
    public val copiedColour: StateFlow<String?> = mutableCopied.asStateFlow()

    /** What is on this phone, whether the server has it or not. */
    public val phone: Phone = Phone(database, revision, { revision.update { it + 1 } })

    /** Removes from the phone what the server has as well. */
    public val space: Space =
        Space(database, revision, scope, directory.resolve("space.json")) { hashes -> answered { api.kept(hashes) } }

    /** What the server draws of an edit. */
    public val serverEditing: ServerEditing = ServerEditing(api, directory.resolve("editing"))

    init {
        scope.launch { send() }
        scope.launch {
            dropFacePictures()
            dropSharedPictures()
        }
        scope.launch { for (wanted in outdated) readOutdated() }
    }

    /** What [view] shows of [scope], as far as it is about the [subject], and again whenever that may have changed. */
    public fun timeline(
        view: TimelineView,
        scope: Scope = Scope.ALL,
        subject: Subject = Subject.ANY,
    ): Flow<Timeline> = followingOf(subject) { readTimeline(it, view, scope, subject) }

    /** The places of what the library shows of [scope], and again whenever they may have changed. */
    public fun places(scope: Scope): Flow<List<PlaceSummary>> = following { readPlaces(it, scope) }

    /**
     * The collections of what the library shows of [scope], and again whenever they may have changed. To gather them takes
     * a moment in a large library, so what was gathered last comes first.
     */
    public fun collections(scope: Scope): Flow<Collections> =
        following { readCollections(it, scope) }
            .onEach { if (it.all != null) gathered[scope] = it }
            .onStart { gathered[scope]?.let { emit(it) } }
            .distinctUntilChanged()

    private val gathered = ConcurrentHashMap<Scope, Collections>()

    /** Whether it is known of each photo to which collections it belongs. */
    public val knowsCollections: Flow<Boolean> =
        revision
            .map { database.look(::knowsCollections) }
            .distinctUntilChanged()
            .flowOn(Dispatchers.IO)

    /** Whether the server recognises what photos show, as far as it has told. */
    public val recognises: Flow<Boolean> =
        revision
            .map { database.look(::tellsContents) }
            .distinctUntilChanged()
            .flowOn(Dispatchers.IO)

    /** Whether everything the server has is here, which it is not either while all of it arrives anew. */
    public val hasEverything: Flow<Boolean> =
        revision
            .map { database.look(::hasEverything) }
            .distinctUntilChanged()
            .flowOn(Dispatchers.IO)

    /**
     * Asks the server how far it is with recognising what the photos of [scope] show; null from one that does not. Fails
     * with an [ApiException] when it cannot be asked.
     */
    public suspend fun recognition(scope: Scope): Recognition? =
        unlessMissing { api.get<Recognition>("api/collections/progress", mapOf("scope" to scope.key)) }

    /** What the user pinned, in their order; null while the server is not known to have pins. */
    public val pins: Flow<List<Pin>?> =
        revision
            .map { database.look(::readPins) }
            .distinctUntilChanged()
            .flowOn(Dispatchers.IO)

    /** What the user pinned as far as [scope] shows it, and again whenever something about it changed; null as [pins]. */
    public fun pinned(scope: Scope): Flow<List<Pinned>?> =
        following(ofPeople = true) { readPinned(it, scope) }.distinctUntilChanged()

    /** The memories of [day] in what the library shows of [scope], the latest year first, and again when they changed. */
    public fun memories(
        day: LocalDate,
        scope: Scope,
    ): Flow<List<Memory>> = following { readMemories(it, day, scope) }.distinctUntilChanged()

    /** What belongs to the memory of [day] in [year], and again whenever that may have changed. */
    public fun memory(
        day: LocalDate,
        year: Int,
        scope: Scope,
    ): Flow<Timeline> = following { readMemory(it, day, year, scope) }

    /** What [day] has to show at a glance, and again when that changed. */
    public fun glimpse(day: LocalDate): Flow<Glimpse> = following { readGlimpse(it, day) }.distinctUntilChanged()

    /** The user's albums and those shared with them, the newest first, and again whenever something about them changed. */
    public fun albums(): Flow<List<Album>> = following(read = ::readAlbums).distinctUntilChanged()

    /** The assets a search found by the [ids] the server has for them, and again whenever they may have changed. */
    public fun found(
        ids: List<String>,
        query: SearchQuery,
    ): Flow<Found> = following { readFound(it, ids, query) }

    /** What the filters of [query] leave, by time and whatever its text is, and again whenever that may have changed. */
    public fun matching(query: SearchQuery): Flow<Timeline> = followingOf(query.subject) { readMatching(it, query) }

    /**
     * The stack of the asset with this [key] as [view] shows it of [scope] and the [subject], and again whenever it may
     * have changed; null when it is in none.
     */
    public fun stack(
        key: Long,
        view: TimelineView,
        scope: Scope = Scope.ALL,
        subject: Subject = Subject.ANY,
    ): Flow<Stack?> =
        revisions(ofPeople = subject.people.isNotEmpty())
            .map { database.look { connection -> readStack(connection, key, view, scope, subject) } }
            .flowOn(Dispatchers.IO)

    /** What [view] shows of the assets with these [keys], each together with all of its stack. */
    public suspend fun withStacks(
        keys: LongArray,
        view: TimelineView,
        scope: Scope = Scope.ALL,
        subject: Subject = Subject.ANY,
    ): Timeline = withContext(Dispatchers.IO) { database.look { readWithStacks(it, keys, view, scope, subject) } }

    /** The people of [scope], and again whenever something about them changed. */
    public fun people(scope: Scope): Flow<People> =
        following(ofPeople = true) { readPeople(it, scope) }.distinctUntilChanged()

    /** The person with this [id], and again whenever something about them changed; null while there is none. */
    public fun person(id: String): Flow<PersonSummary?> =
        revisions(ofPeople = true)
            .map { database.look { connection -> readPerson(connection, id) } }
            .distinctUntilChanged()
            .flowOn(Dispatchers.IO)

    /** The faces of the person with this [id] that may stand for them, the largest first. */
    public suspend fun facesOf(id: String): List<Face> =
        withContext(Dispatchers.IO) { database.look { readFacesOf(it, id) } }

    /** The faces in the asset with this [key], and again whenever they changed. */
    public fun faces(key: Long): Flow<List<SeenFace>> =
        revisions(ofPeople = true)
            .map { database.look { connection -> readFaces(connection, key) } }
            .distinctUntilChanged()
            .flowOn(Dispatchers.IO)

    /**
     * Asks the server whether it looks for faces, which [people] says from then on, and how many questions it has about
     * the people of [scope]. Fails with an [ApiException] when it cannot be asked.
     */
    public suspend fun askAboutPeople(scope: Scope): Int {
        val answer = unlessMissing { api.get<PeopleAnswer>("api/people", mapOf("scope" to scope.key)) }
        val changed =
            withContext(Dispatchers.IO) {
                // A server that knows nothing of people does not look for them either.
                database.write { keepFindsFaces(it, answer?.enabled == true) }
            }
        if (changed) peopleRevision.update { it + 1 }
        return answer?.suggestionCount ?: 0
    }

    /** The revision of what is read, also of people and faces if it is [ofPeople]. */
    private fun revisions(ofPeople: Boolean): Flow<Long> =
        if (ofPeople) combine(revision, peopleRevision, Long::plus) else revision

    private fun <T> followingOf(
        subject: Subject,
        read: (SQLiteConnection) -> T,
    ) = following(ofPeople = subject.people.isNotEmpty(), read)

    /** What [read] finds, and again whenever that may have changed. */
    private fun <T> following(
        ofPeople: Boolean = false,
        read: (SQLiteConnection) -> T,
    ): Flow<T> =
        revisions(ofPeople)
            .transform {
                val started = TimeSource.Monotonic.markNow()
                emit(database.scan(read))
                // A first sync changes the store many times a second, and a large timeline takes a while to read.
                delay(maxOf(LEAST_PAUSE, started.elapsedNow() * 2))
            }.flowOn(Dispatchers.IO)

    /** Whether the user is a member of the shared library. */
    public val hasSharedLibrary: Flow<Boolean> =
        revision
            .map { database.look { connection -> sharedLibrary(connection) != null } }
            .distinctUntilChanged()
            .flowOn(Dispatchers.IO)

    /** The asset with this key, and again whenever something about it changed; null while the store has none. */
    public fun asset(key: Long): Flow<Asset?> =
        revision
            .map { database.look { connection -> readAsset(connection, key) }?.let(::told) }
            .distinctUntilChanged()
            .flowOn(Dispatchers.IO)

    /** Only the painter knows the looks there are. */
    private fun told(asset: Asset): Asset {
        val colour = asset.edit?.takeIf { asset.isRedrawn && it.isAdjusted }?.colour ?: return asset
        return if (painter.knows(colour)) asset else asset.copy(lacksLight = true)
    }

    /** What the library holds of the files with these SHA-256 [hashes], in or out of the trash. */
    public suspend fun known(hashes: List<String>): Map<String, KnownFile> =
        withContext(Dispatchers.IO) { database.look { readKnown(it, hashes) } }

    /**
     * The file with a rendition of an asset, fetched when the phone does not have it and [fetch] allows; null when
     * there is none, such as before the server made it. An edit the server has yet to draw is drawn here, which takes
     * a picture without it. Fails with an [ApiException] when the server cannot be asked.
     */
    public suspend fun image(
        key: Long,
        rendition: Rendition,
        fetch: Boolean = true,
    ): File? =
        withContext(Dispatchers.IO) {
            if (key >= ALBUM_KEYS) return@withContext obtain(database.look { wantedOfAlbum(it, key, rendition) }, fetch)
            val drawing = database.look { readDrawing(it, key) }
            if (drawing != null) {
                drawn(key, drawing, rendition, fetch)
            } else {
                obtain(database.look { wantedOfShown(it, key, rendition) }, fetch)
            }
        }

    /** A rendition of the file the photo with this [key] is made from, without its edit, as [image] has it. */
    public suspend fun unedited(
        key: Long,
        rendition: Rendition,
        fetch: Boolean = true,
    ): File? = withContext(Dispatchers.IO) { obtain(database.look { wantedOfFile(it, key, rendition) }, fetch) }

    /**
     * The thumbnail of the photo with this [key] without its edit, by which the server fits looks to it. Null when there
     * is no such photo, or without [fetch] none here. Fails with an [ApiException] when the server cannot be asked, and
     * with its `not_ready` while it is still making one.
     */
    public suspend fun thumbnailOfFile(
        key: Long,
        fetch: Boolean,
    ): File? =
        withContext(Dispatchers.IO) {
            val wanted = database.look { wantedOfFile(it, key, Rendition.THUMBNAIL) } ?: return@withContext null
            kept(wanted) ?: if (fetch) answered { fetchExisting(wanted) } else null
        }

    /**
     * A rendition of the photo with this [key] as it was taken, as [image] has that of what it shows; null when it shows
     * as that. Some are made when somebody first asks for them, for which this waits about a minute.
     */
    public suspend fun original(
        key: Long,
        rendition: Rendition,
        fetch: Boolean = true,
    ): File? =
        withContext(Dispatchers.IO) {
            val wanted = database.look { wantedOfOriginal(it, key, rendition) } ?: return@withContext null
            kept(wanted) ?: if (fetch) fetchOnceMade(wanted) else null
        }

    private suspend fun fetchOnceMade(wanted: WantedFile): File? {
        val request = Request.Builder().url(api.url(wanted.path, wanted.query)).build()
        var pause = FIRST_PAUSE
        repeat(MOST_TRIES) {
            try {
                return answered { download(request) { media.write(wanted.rendition, wanted.id, wanted.version, it) } }
            } catch (e: ApiException.Refused) {
                if (e.status != 404) throw e
                if (e.code != "not_ready") return null
            }
            delay(pause)
            pause = minOf(pause * 1.5, LONGEST_PAUSE)
        }
        return null
    }

    private suspend fun obtain(
        wanted: WantedFile?,
        fetch: Boolean,
    ): File? = wanted?.let { kept(it) ?: if (fetch) fetch(it) else null }

    private fun kept(wanted: WantedFile) =
        if (wanted.shared == null) {
            media.find(wanted.rendition, wanted.id, wanted.version)
        } else {
            media.findShared(wanted.rendition, wanted.id, wanted.version)
        }

    private suspend fun drawn(
        key: Long,
        drawing: Drawing,
        rendition: Rendition,
        fetch: Boolean,
    ): File? {
        // The server draws it in full.
        val side = rendition.side ?: return null
        media.find(rendition, drawing.id, drawing.version)?.let { return it }
        val redrawn = drawing.redrawn
        val sources =
            database.look { connection ->
                drawing.sourcesFor(rendition).mapNotNull {
                    if (redrawn.isOfFile) wantedOfFile(connection, key, it) else wantedOfShown(connection, key, it)
                }
            }
        val own = if (redrawn.isOfFile) phone.unedited(key) else null
        val table = redrawn.table?.let { sha256 -> database.look { readTable(it, sha256) } }
        val light = redrawn.light?.let { EditLight(it, table) }
        val picture =
            sources.firstNotNullOfOrNull(::kept)?.let { painter.draw(it, redrawn.edit, light, side) }
                ?: own?.let { painter.draw(it, redrawn.edit, light, side) }
                ?: obtain(sources.firstOrNull(), fetch)?.let { painter.draw(it, redrawn.edit, light, side) }
                ?: return null
        return try {
            media.write(rendition, drawing.id, drawing.version, Buffer().write(picture))
        } catch (_: IOException) {
            // The phone is full, which the sync tells.
            null
        }
    }

    /**
     * The file with the picture of the face with this [key], fetched as [image] is; null when there is none, such as
     * after the face was deleted.
     */
    public suspend fun faceImage(
        key: Long,
        fetch: Boolean = true,
    ): File? =
        withContext(Dispatchers.IO) {
            val (id, version) = database.look { readFace(it, key) } ?: return@withContext null
            media.findFace(id, version) ?: if (fetch) fetchFace(key, id, version) else null
        }

    /** Where to cut out the face with this [key], while the server does not know of its place; null once it does. */
    public suspend fun cutOut(key: Long): CutOut? =
        withContext(Dispatchers.IO) { database.look { readCutOut(it, key) } }

    private suspend fun fetchFace(
        key: Long,
        id: String,
        version: Int,
    ): File? {
        val request = Request.Builder().url(api.url("api/faces/$id/thumbnail")).build()
        val file = unlessMissing { download(request) { media.writeFace(id, version, it) } } ?: return null
        // Its picture must not outlive a face that was deleted meanwhile.
        if (database.look { readFace(it, key) } != null) return file
        file.delete()
        return null
    }

    /** Deletes the pictures of faces that are gone. */
    private fun dropFacePictures() =
        database.look { connection ->
            connection.prepare("SELECT 1 FROM faces WHERE id = ?").use { face ->
                media.keepFaces { id ->
                    face.reset()
                    face.bind(id).step()
                }
            }
        }

    private fun requestOf(wanted: WantedFile) = Request.Builder().url(api.url(wanted.path, wanted.query)).build()

    /** One of the user's own libraries; fails when it is not there. */
    private suspend fun fetchExisting(wanted: WantedFile): File =
        download(requestOf(wanted)) { media.write(wanted.rendition, wanted.id, wanted.version, it) }

    private suspend fun fetch(wanted: WantedFile): File? {
        if (wanted.shared == null) {
            return unlessMissing { fetchExisting(wanted) }
        }
        val file =
            unlessMissing {
                download(requestOf(wanted)) { media.writeShared(wanted.rendition, wanted.id, wanted.version, it) }
            } ?: return null
        // What somebody else shows must not outlive that they stopped meanwhile.
        if (database.look { albumPicture(it, wanted.shared) } != null) return file
        file.delete()
        return null
    }

    /** Deletes the pictures of others that no album shows the user any more. */
    private fun dropSharedPictures() =
        database.look { connection ->
            connection.prepare("SELECT 1 FROM online_entries WHERE asset_id = ? AND in_library = 0").use { entry ->
                media.keepShared { id ->
                    entry.reset()
                    entry.bind(id).step()
                }
            }
        }

    private suspend fun download(
        request: Request,
        write: (BufferedSource) -> File,
    ): File =
        api.exchange(request) { response ->
            // What a hotel's sign-in page answers must not be kept as the photo.
            if (response.body.contentType()?.type != "image") throw ApiException.Unexpected(response.code)
            write(response.body.source())
        }

    /** What [ask] gets for something the user opened; null when the server says there is no such thing. */
    private suspend fun <T : Any> unlessMissing(ask: suspend () -> T?): T? =
        try {
            answered(ask)
        } catch (e: ApiException.Refused) {
            if (e.status == 404) null else throw e
        }

    /** What [ask] gets for something the user opened, which may also show that the device was signed out. */
    private suspend fun <T> answered(ask: suspend () -> T): T =
        try {
            ask()
        } catch (e: ApiException.Refused) {
            if (e.code == "unauthenticated") report(e)
            throw e
        }

    /**
     * Writes the file that [asset] shows to [target], from the server unless the phone has it already, and tells
     * [onBytes] how much is there. False when the server does not have it any more. Fails with an [ApiException] when
     * the server does not give all of it, and with [NoRoom] when the phone cannot keep it; then nothing is left of it.
     */
    public suspend fun save(
        asset: Asset,
        target: File,
        onBytes: (Long) -> Unit,
    ): Boolean =
        withContext(Dispatchers.IO) {
            var whole = false
            try {
                whole =
                    saveKept(asset, target, onBytes) || unlessMissing { saveFetched(asset, target, onBytes) } != null
                whole
            } finally {
                if (!whole) target.delete()
            }
        }

    private suspend fun saveKept(
        asset: Asset,
        target: File,
        onBytes: (Long) -> Unit,
    ): Boolean {
        val kept =
            try {
                image(asset.key, Rendition.ORIGINAL, fetch = false)?.inputStream()
            } catch (_: IOException) {
                // The cache let go of it just now.
                null
            } ?: return false
        kept.use { copy(it, target, onBytes) }
        return true
    }

    private suspend fun saveFetched(
        asset: Asset,
        target: File,
        onBytes: (Long) -> Unit,
    ): Unit? {
        val id = idOf(asset.key) ?: return null
        val address = api.url("api/assets/$id/resources/${asset.shown.id}/original")
        return api.exchange(Request.Builder().url(address).build()) { response ->
            copy(response.body.byteStream(), target, onBytes)
            // What a hotel's sign-in page answers is not the file.
            if (target.length() != asset.shown.size) throw ApiException.Unexpected(response.code)
        }
    }

    /** What the user may know of the picture with this [key], which is seen through an album; null once it is not. */
    public fun sharedPicture(key: Long): Flow<SharedPicture?> =
        revision
            .map { database.look { connection -> readSharedPicture(connection, key) } }
            .distinctUntilChanged()
            .flowOn(Dispatchers.IO)

    /**
     * Writes the file of the picture with this [key], which is seen through an album that allows it, into [directory],
     * as [save] does, and answers with it; null when the album does not show it any more.
     */
    public suspend fun saveShared(
        key: Long,
        directory: File,
        onBytes: (Long) -> Unit,
    ): SavedFile? =
        withContext(Dispatchers.IO) {
            val picture = database.look { albumPicture(it, key) } ?: return@withContext null
            val request = Request.Builder().url(api.url("${picture.path}/original")).build()
            var saved: SavedFile? = null
            val target = directory.resolve("partial")
            try {
                answered {
                    api.exchange(request) { response ->
                        // What a hotel's sign-in page answers is not the file.
                        val name = attachmentName(response.header("Content-Disposition"))
                        if (name == null) throw ApiException.Unexpected(response.code)
                        copy(response.body.byteStream(), target, onBytes)
                        val file = directory.resolve(name)
                        if (!target.renameTo(file)) throw NoRoom(IOException("cannot write $file"))
                        saved = SavedFile(file, response.body.contentType()?.let { "${it.type}/${it.subtype}" })
                    }
                }
                saved
            } catch (e: ApiException.Refused) {
                if (e.code == "asset_not_found") null else throw e
            } finally {
                target.delete()
            }
        }

    private fun copy(
        from: InputStream,
        target: File,
        onBytes: (Long) -> Unit,
    ) {
        val buffer = ByteArray(BUFFER)
        var written = 0L
        written { target.outputStream() }.use { to ->
            while (true) {
                val read = from.read(buffer)
                if (read < 0) break
                written { to.write(buffer, 0, read) }
                written += read
                onBytes(written)
            }
        }
    }

    /** Tells what goes wrong with the phone's storage from what goes wrong with the connection. */
    private fun <T> written(write: () -> T): T =
        try {
            write()
        } catch (e: IOException) {
            throw NoRoom(e)
        }

    /** The links to an album, the newest first. The phone keeps none, so all about them needs the server. */
    public suspend fun albumLinks(album: String): List<AlbumLink> = answered { api.albumLinks(album) }

    /** Makes a link to an album and answers with its address, which nobody can look up later. */
    public suspend fun createAlbumLink(
        album: String,
        link: NewAlbumLink,
    ): String = answered { api.createAlbumLink(album, link) }

    public suspend fun changeAlbumLink(
        album: String,
        link: String,
        change: AlbumLinkChange,
    ): Unit = answered { api.changeAlbumLink(album, link, change) }

    /** Ends a link for good, also for those who opened it before. */
    public suspend fun revokeAlbumLink(
        album: String,
        link: String,
    ): Unit = answered { api.revokeAlbumLink(album, link) }

    /** Whether an admin lets links to albums take photos of guests. */
    public suspend fun guestsMayAdd(): Boolean = answered { api.guestSummary().enabled }

    private val requests =
        object : Requests {
            override val scope = this@Library.scope

            override suspend fun <T> answered(ask: suspend () -> T): T = this@Library.answered(ask)

            override suspend fun refresh() = this@Library.refresh()
        }

    /** Whom the user shares with and what they did. */
    public val household: Household = Household(api, requests, database, revision)

    /** Whom the user's albums are shared with. */
    public val albumMembers: AlbumMembers = AlbumMembers(api, requests, userId)

    /** What can be laid on the light and colour of photos. */
    public val presets: Presets = Presets(api, requests, database, revision) { revision.update { it + 1 } }

    /** What the user's smart albums show. */
    public val albumRules: AlbumRules = AlbumRules(api, requests, database) { command(it) }

    /** Asks the server for what the files of an asset say beyond what is synced; null when it has no such asset. */
    public suspend fun metadata(key: Long): Metadata? {
        val id = idOf(key) ?: return null
        return unlessMissing { api.get<Metadata>("api/assets/$id") }
    }

    /**
     * Asks the server for the text in the photo with this [key], in the order one reads it and where the photo shows it,
     * or where the [original] has it. The words that [find] looks for are marked. There is none in a photo the server
     * does not have, and from a server that reads no text. Fails with an [ApiException] when it cannot be asked.
     */
    public suspend fun text(
        key: Long,
        find: String? = null,
        original: Boolean = false,
    ): List<TextLine> =
        seenIn(key, original, List<TextLine>::shownIn) { id, query ->
            val asked = query + listOfNotNull(find?.let { "find" to it })
            api.get<AssetText>("api/assets/$id/text", asked).lines
        }

    /** Asks for the QR codes in a photo, as [text] does for what is written there. */
    public suspend fun codes(
        key: Long,
        original: Boolean = false,
    ): List<PhotoCode> =
        seenIn(key, original, List<PhotoCode>::shownIn) { id, query ->
            api.get<AssetCodes>("api/assets/$id/codes", query).codes
        }

    /** What to [ask] of a photo by its id, and where an edit that the phone draws itself shows it. */
    private suspend fun <T : Any> seenIn(
        key: Long,
        original: Boolean,
        shownIn: List<T>.(PhotoEdit, PhotoSize) -> List<T>,
        ask: suspend (String, Map<String, String>) -> List<T>,
    ): List<T> {
        val photo = withContext(Dispatchers.IO) { database.look { readTextOf(it, key) } } ?: return emptyList()
        val edit = photo.drawn.takeUnless { original }
        if (edit != null && photo.size == null) return emptyList()
        val query = if (original || edit != null) mapOf("original" to "true") else emptyMap()
        val seen = unlessMissing { ask(photo.id, query) }.orEmpty()
        return if (edit == null || photo.size == null) seen else seen.shownIn(edit, photo.size)
    }

    /**
     * The video of an asset for one player, which loads through [calls] and decodes [codecs]: its light version, unless
     * the [original] is wanted. Null when there is nothing to play.
     */
    public suspend fun video(
        key: Long,
        codecs: Set<VideoCodec>,
        original: Boolean = false,
    ): VideoFile? {
        val shared = withContext(Dispatchers.IO) { database.look { albumPicture(it, key) } }
        val path = shared?.path ?: idOf(key)?.let { "api/assets/$it" } ?: return null
        val query = mapOf("codecs" to codecs.joinToString(",") { it.text })
        return VideoFile(
            light = if (original) null else api.url("$path/video", query + ("quality" to "light")),
            best = api.url("$path/video", query),
        )
    }

    /** Whether the player that plays [video] has its light version and could play the original as well. */
    public suspend fun standsInForOriginal(video: VideoFile): Boolean {
        if (!video.isLight) return false
        val request =
            Request
                .Builder()
                .url(video.best)
                .header("Range", "bytes=0-0")
                .build()
        return try {
            api.exchange(request) { it.header("Elea-Has-Light-Version") != null }
        } catch (_: ApiException) {
            false
        }
    }

    /**
     * Asks the server for up to [limit] assets that show what [query] describes, from the one numbered [offset] on.
     * Fails with an [ApiException] when the server cannot be asked or does not search.
     */
    public suspend fun search(
        query: SearchQuery,
        offset: Int,
        limit: Int,
    ): SearchPage {
        val answer =
            answered { api.send<JsonObject, SearchAnswer>("POST", "api/search", query.body(offset, limit)) }
        return answer.page()
    }

    private val searches = MutableStateFlow(0L)

    /** What was searched for on this phone, the latest first. */
    public val recentSearches: Flow<List<String>> =
        searches.map { database.look(::readRecentSearches) }.flowOn(Dispatchers.IO)

    public suspend fun rememberSearch(text: String): Unit = changeSearches { rememberSearch(it, text) }

    public suspend fun forgetSearch(text: String): Unit = changeSearches { forgetSearch(it, text) }

    private suspend fun changeSearches(change: (SQLiteConnection) -> Unit) =
        withContext(Dispatchers.IO) {
            try {
                database.write(change)
                searches.update { it + 1 }
            } catch (_: SQLiteException) {
                // The phone is full, which the sync tells; a search is no worse for not being remembered.
            }
        }

    /**
     * The file with a [tile] of the map in this [look]. The server draws it; the phone keeps it and shows an old one when
     * there is no newer one to be had. Without [fetch], null unless the phone has one that is not old. Fails with
     * an [ApiException] when there is none.
     */
    public suspend fun tile(
        tile: Tile,
        look: TileLook,
        fetch: Boolean = true,
    ): File? =
        withContext(Dispatchers.IO) {
            val kept = media.find(tile, look)
            if (kept != null && !media.isOld(tile, look)) return@withContext kept
            if (!fetch) return@withContext null
            val request = Request.Builder().url(api.url("api/map/tiles/${tile.path}", look.query)).build()
            try {
                answered { download(request) { media.write(tile, look, it) } }
            } catch (e: ApiException) {
                kept ?: throw e
            }
        }

    /** Sends the requests of a video player, signed in as the user. */
    public val calls: Call.Factory get() = api.calls

    private suspend fun idOf(key: Long): String? =
        withContext(Dispatchers.IO) {
            database
                .look { it.query("SELECT id FROM assets WHERE key = ?", key) { row -> row.getText(0) } }
                .firstOrNull()
        }

    /**
     * Changes the assets with these keys, all or none: at once in the store, and on the server as soon as it can be
     * reached, in the order changes were made, also after the app was closed. Says whether that was possible, else
     * [refused] says why not.
     */
    public suspend fun change(
        change: Change,
        keys: LongArray,
    ): Boolean = enqueue { changes.enqueue(change, keys) }

    /**
     * Gives the asset with this [key] another caption, as [change] does; none if nothing is left of [caption] without
     * what is around it.
     */
    public suspend fun setCaption(
        key: Long,
        caption: String,
    ): Boolean = enqueue { changes.caption(key, captionOf(caption).ifEmpty { null }) }

    /** Has this phone show the [album] in another [order], which is no change to the album. */
    public suspend fun setOrder(
        album: String,
        order: AlbumOrder,
    ): Boolean =
        enqueue {
            changes.setOrder(album, order)
            true
        }

    /** Changes albums, all or none, as [change] does assets. */
    public suspend fun change(albumChanges: List<AlbumChange>): Boolean = enqueue { changes.enqueue(albumChanges) }

    /** Changes the pins, as [change] does assets. */
    public suspend fun change(change: PinChange): Boolean = enqueue { changes.enqueue(change) }

    /**
     * Changes people, as [change] does assets. Says what takes it back; null when it changed nothing, or was not
     * possible, about which [refused] tells.
     */
    public suspend fun change(change: PersonChange): PeopleUndo? = undoable { changes.enqueue(change) }

    /** Changes where faces are, as [change] does people. */
    public suspend fun change(change: FaceChange): PeopleUndo? = undoable { changes.enqueue(change) }

    private suspend fun undoable(change: () -> PeopleUndo?): PeopleUndo? {
        var undo: PeopleUndo? = null
        enqueue(ofPeople = true) {
            undo = change()
            undo != null
        }
        return undo
    }

    /** Takes a change of people back, as far as nobody changed it since, also after the server took it. */
    public suspend fun undo(undo: PeopleUndo): Boolean = enqueue(ofPeople = true) { changes.enqueue(undo) }

    /**
     * Corrects when or where the assets with these [keys] were taken, as [change] does assets. Assets without a capture
     * time are left out where there is one to go from. Says what takes it back; null when it changed nothing, or was
     * not possible, about which [refused] tells.
     */
    public suspend fun correct(
        correction: Correction,
        keys: LongArray,
    ): CorrectionUndo? {
        var undo: CorrectionUndo? = null
        enqueue {
            undo = changes.enqueue(correction, keys)
            undo != null
        }
        return undo
    }

    /** Takes a correction back, as far as nobody corrected the same since, also after the server took it. */
    public suspend fun undo(undo: CorrectionUndo): Boolean =
        enqueue {
            changes.enqueue(undo)
            true
        }

    /**
     * Says of the photos with these [keys] that they do not show [content], as [change] changes assets. Those that do not
     * already are left out. Says what takes it back; null when it changed nothing, or was not possible, about which
     * [refused] tells.
     */
    public suspend fun deny(
        content: PhotoContent,
        keys: LongArray,
    ): ContentUndo? = said { changes.deny(content, keys) }

    /** Says that the photo with this [key] [shows] just these, as [deny] does. */
    public suspend fun recognise(
        key: Long,
        shows: Set<PhotoContent>,
    ): ContentUndo? = said { changes.recognise(key, shows) }

    private suspend fun said(say: () -> ContentUndo?): ContentUndo? {
        var undo: ContentUndo? = null
        enqueue {
            undo = say()
            undo != null
        }
        return undo
    }

    /** Takes back what was said of what photos show, as far as it is so still, also after the server took it. */
    public suspend fun undo(undo: ContentUndo): Boolean = enqueue { changes.enqueue(undo) }

    /**
     * Goes back to what the files of the assets with these [keys] say about when they were taken. Only the server knows
     * what that is, and whether they were corrected at all, so nothing could show until it answers: it is asked now
     * rather than some time later. Of those it leaves out as they are gone or in the trash, [refused] tells.
     */
    public suspend fun resetTimes(keys: LongArray): ResetOutcome = reset(ofLocation = false, keys)

    /** The same of where they were taken. */
    public suspend fun resetLocations(keys: LongArray): ResetOutcome = reset(ofLocation = true, keys)

    private suspend fun reset(
        ofLocation: Boolean,
        keys: LongArray,
    ): ResetOutcome =
        scope
            .async {
                val done = ArrayList<CorrectionUndo.Done>()
                val leftOut = ArrayList<ApiException.Refused>()
                var failure: ApiException? = null
                try {
                    database.look { shownOf(it, keys) }.chunked(MAX_COMMAND_ASSETS).forEach { chunk ->
                        resetOthers(ofLocation, chunk, leftOut)?.let { done += it }
                    }
                } catch (e: ApiException) {
                    failure = e
                }
                if (done.isEmpty()) {
                    failure = failure ?: leftOut.lastOrNull()
                } else {
                    leftOut.forEach { refusals.add(RefusedChange(it.code, LeftOut(null, it.assetIds.size))) }
                }
                val field = if (ofLocation) Field.LOCATION else Field.CAPTURE_TIME
                ResetOutcome(if (done.isEmpty()) null else CorrectionUndo(field, done), failure)
            }.await()

    /** Resets the [assets] but those the server says are gone or in the trash, which go to [leftOut]; null without others. */
    private suspend fun resetOthers(
        ofLocation: Boolean,
        assets: List<Pair<String, Taken>>,
        leftOut: MutableList<ApiException.Refused>,
    ): CorrectionUndo.Done? {
        var left = assets
        while (left.isNotEmpty()) {
            try {
                val command = command(resetCommand(ofLocation, left.map { it.first }))
                return database.look { doneSince(it, command, left) }
            } catch (e: ApiException.Refused) {
                val others = left.filterNot { (asset, _) -> asset in e.assetIds }
                if (!saysGone(e.code) || others.size == left.size) throw e
                leftOut += e
                left = others
            }
        }
        return null
    }

    /** When the assets with these [keys] were taken that can be corrected; null for each nobody knows that of. */
    public suspend fun moments(keys: LongArray): List<Moment?> =
        withContext(Dispatchers.IO) { database.look { shownOf(it, keys) }.map { (_, taken) -> taken.moment } }

    /**
     * Changes how the photos with these [keys] are shown, as [change] does assets. Says what takes it back; null when it
     * changed nothing, or was not possible, about which [refused] tells.
     */
    public suspend fun edit(
        change: EditChange,
        keys: LongArray,
    ): EditUndo? {
        var undo: EditUndo? = null
        enqueue {
            undo = changes.enqueue(change, keys)
            undo != null
        }
        return undo
    }

    /**
     * Copies the light and colour of the one photo among the assets with these [keys]. Says whether it has any of its own;
     * otherwise what was copied before stays.
     */
    public suspend fun copyColour(keys: LongArray): Boolean {
        val colour = withContext(Dispatchers.IO) { database.look { readColour(it, keys) } } ?: return false
        mutableCopied.value = colour
        return true
    }

    /**
     * Gives the photos with these [keys] the light and colour copied last in place of their own, as [change] does assets.
     * Null without any or when it was not possible, about which [refused] tells.
     */
    public suspend fun pasteColour(keys: LongArray): Restyling.Done? {
        val change = EditChange.Paste(copiedColour.value ?: return null)
        var undo: EditUndo? = null
        val isDone =
            enqueue {
                undo = changes.enqueue(change, keys)
                undo != null
            }
        return if (isDone) Restyling.Done(undo) else null
    }

    /** Which of the photos with these [keys] a style can be laid on. */
    public suspend fun stylable(keys: LongArray): Stylable =
        withContext(Dispatchers.IO) { database.look { stylableAmong(it, keys) } }

    /** The photo with this [key] for a style; null when there is none it could be laid on. */
    public suspend fun unstyled(key: Long): Unstyled? =
        withContext(Dispatchers.IO) { database.look { readUnstyled(it, key) } }

    /**
     * Shows [photos] with the [style] that was laid on each and queues that for the server, which lays it on them itself:
     * an `EditStyle` of the server on any photo. All or none; null when that was not possible, about which [refused]
     * tells.
     */
    public suspend fun restyle(
        photos: List<Restyled>,
        style: String,
    ): Restyling? {
        var restyling: Restyling? = null
        enqueue {
            restyling = changes.restyle(photos, style)
            (restyling as? Restyling.Done)?.undo != null
        }
        return restyling
    }

    /**
     * The edits that the photo with this [key] ever had, oldest first, in the JSON of the server; null for a photo that is
     * not there. Fails with an [ApiException] when the server cannot be asked.
     */
    public suspend fun editHistory(key: Long): String? =
        idOf(key)?.let { answered { api.get<JsonObject>("api/assets/$it/edits") }.toString() }

    /** Takes edits back, as far as the photos were not edited again since, also after the server took them. */
    public suspend fun undo(undo: EditUndo): Boolean =
        enqueue {
            changes.enqueue(undo)
            true
        }

    /** Asks the server for places by their [name], the likeliest first. Fails with an [ApiException] when it cannot. */
    public suspend fun placesNamed(name: String): List<KnownPlace> =
        answered { api.get<List<PlaceAnswer>>("api/places/search", mapOf("name" to name)) }.map {
            KnownPlace(it.id, Place(it.city, it.region, it.countryCode, it.de), Coordinates(it.latitude, it.longitude))
        }

    /**
     * Makes the people with the ids [others] one with [kept], who takes the first of their names without one of their
     * own. That is up to the server: it knows best what each of them is by now, and one it refused later would have to
     * be taken apart again with all that was said about them since. Fails with an [ApiException] when it cannot be
     * asked or refuses.
     */
    public suspend fun merge(
        kept: String,
        others: List<String>,
    ): PeopleUndo = PeopleUndo(PeopleUndo.Means.Commands(listOf(PeopleUndo.Done(command(mergeCommand(kept, others))))))

    /** Says that two people are not the same, about which only the server asks. Fails as [merge] does. */
    public suspend fun keepApart(
        person: String,
        other: String,
    ): PeopleUndo = PeopleUndo(PeopleUndo.Means.Commands(listOf(PeopleUndo.Done(command(apartCommand(person, other))))))

    /** Has the server do [command] now and brings what came of it; answers with the id of the command. */
    private suspend fun command(command: JsonObject): String =
        scope
            .async {
                answered {
                    deliver()
                    val id = newId()
                    api.send<JsonObject, JsonObject>("POST", "api/commands", requestOf(id, command))
                    refresh()
                    id
                }
            }.await()

    /** Waits until the server has the queued changes, which what comes now may build on. */
    private suspend fun deliver() {
        if (status.value.waiting == 0) return
        // Fails at once without a connection, and otherwise ends the pause after the last failure.
        refresh()
        if (status.value.problem == null) {
            withTimeoutOrNull(DELIVERY) { status.first { it.waiting == 0 } }?.let { return }
        }
        throw ApiException.Unreachable(IOException("changes still wait for the server"))
    }

    /**
     * What the server is not sure about the people of [scope]. Fails with an [ApiException] when it cannot be asked.
     * What this phone does not know, or the user has said something about meanwhile, is left out.
     */
    public suspend fun suggestions(scope: Scope): Suggestions {
        val answer = answered { api.get<SuggestionsAnswer>("api/people/suggestions", mapOf("scope" to scope.key)) }
        return withContext(Dispatchers.IO) { database.look { readSuggestions(it, answer) } }
    }

    /** Runs [change], which says whether it changed anything, to its end, also when whoever asked for it is gone. */
    private suspend fun enqueue(
        ofPeople: Boolean = false,
        change: () -> Boolean,
    ): Boolean =
        scope
            .async {
                try {
                    if (change()) {
                        changed(ofPeople)
                        outbox.trySend(Unit)
                    }
                    true
                } catch (e: Impossible) {
                    refusals.add(RefusedChange(e.code))
                    false
                } catch (_: SQLiteException) {
                    refusals.add(RefusedChange(code = null))
                    false
                }
            }.await()

    private fun changed(ofPeople: Boolean) {
        mutableStatus.update { it.copy(waiting = changes.waiting()) }
        (if (ofPeople) peopleRevision else revision).update { it + 1 }
    }

    /** Sends queued changes one at a time. One that cannot get through now holds up those after it. */
    private suspend fun send() {
        var failures = 0
        while (true) {
            try {
                val next = if (status.value.signedOut) null else changes.next()
                if (next == null) outbox.receive() else send(next)
                failures = 0
            } catch (e: ApiException) {
                report(e)
                failures += 1
            } catch (_: SQLiteException) {
                mutableStatus.update { it.copy(problem = Problem.STORAGE) }
                failures += 1
            }
            if (failures > 0) withTimeoutOrNull(backoff(failures)) { outbox.receive() }
        }
    }

    private fun requestOf(
        id: String,
        command: JsonObject,
    ) = buildJsonObject {
        put("id", id)
        put("command", command)
    }

    /** The change as a command this server reads: one that knows no perspective refuses an edit that mentions one. */
    private suspend fun commandOf(next: QueuedChange): JsonObject {
        val command = next.command()
        if (next.field != Field.PHOTO_EDIT) return command
        // Asked again as long as it knew none, since it may have been updated.
        if (serverEditing.level.value < PERSPECTIVE_SINCE) serverEditing.refresh()
        return if (serverEditing.level.value < PERSPECTIVE_SINCE) command.withoutEmptyPerspective() else command
    }

    /** Sends a change; throws when it cannot get through now. */
    private suspend fun send(next: QueuedChange) {
        // Before the change itself goes out: when the server does not say what it knows, that is no word on the change.
        val command = if (next.field == Field.SHARED) null else commandOf(next)
        try {
            if (command == null) {
                api.tell("POST", "api/assets/move", next.move())
            } else {
                api.send<JsonObject, JsonObject>("POST", "api/commands", requestOf(next.commandId, command))
            }
            changes.sent(next.id)
            mutableStatus.update { it.copy(waiting = changes.waiting()) }
        } catch (e: ApiException) {
            if (e !is ApiException.Refused || e.passes()) throw e
            val refused = changes.refused(next, e.code, e.assetIds)
            changed(next.field.isOfPeople)
            refused?.let(refusals::add)
        }
        // Brings what the server made of it, after which the change is no longer needed.
        if (status.value.waiting == 0) scope.launch { refresh() }
    }

    /**
     * Keeps the library in step with the server for as long as it runs, which is while the app is in front: it syncs,
     * and again on every change the server tells of. [networks] emits when the phone gets another network, which is
     * worth a new try at once. Returns only when the server signs the device out.
     */
    public suspend fun follow(networks: Flow<Any?>) {
        coroutineScope {
            val wanted = Channel<Unit>(Channel.CONFLATED)
            val following =
                launch {
                    launch { keepSynced(wanted) }
                    networks.collectLatest {
                        wanted.trySend(Unit)
                        followEvents { wanted.trySend(Unit) }
                    }
                }
            status.first { it.signedOut }
            following.cancel()
        }
    }

    private suspend fun keepSynced(wanted: Channel<Unit>) {
        var failures = 0
        while (true) {
            refresh()
            if (status.value.problem == null) {
                failures = 0
                wanted.receive()
            } else {
                failures += 1
                withTimeoutOrNull(backoff(failures)) { wanted.receive() }
            }
        }
    }

    private suspend fun followEvents(changed: () -> Unit) {
        var failures = 0
        while (true) {
            val opened = TimeSource.Monotonic.markNow()
            var connected = false
            try {
                api.changeEvents {
                    connected = true
                    changed()
                }
            } catch (e: ApiException) {
                // A stream that breaks off says nothing yet; the next try shows whether the server is still there.
                if (!connected) report(e)
            }
            if (opened.elapsedNow() >= HEALTHY) failures = 0
            failures += 1
            delay(backoff(failures))
        }
    }

    private val requested = AtomicLong()
    private val syncing = Mutex()
    private var covered = 0L

    /**
     * Brings the store up to date; [status] tells how that went. Only one sync runs at a time: whoever asks meanwhile
     * waits for one that begins after they asked.
     */
    public suspend fun refresh() {
        val request = requested.incrementAndGet()
        syncing.withLock {
            if (covered >= request || status.value.signedOut) return
            val covers = requested.get()
            mutableStatus.update { it.copy(syncing = true) }
            try {
                // What the server had before all that follows is in what follows, and no change needs to stay on top.
                val sync = changes.beginSync()
                val told =
                    coroutineScope {
                        launch { guests.count() }
                        household.inbox.fetch()
                    }
                fetchAlbums()
                fetchPins()
                pull(sync)
                told?.let(household.inbox::keep)
                mutableStatus.update { it.copy(complete = true, problem = null) }
                refreshed.update { it + 1 }
                outdated.trySend(Unit)
                // The server answers again; changes that wait for it need not wait any longer.
                outbox.trySend(Unit)
                if (beginsAnew()) pull(sync)
            } catch (e: ApiException) {
                report(e)
            } catch (_: SQLiteException) {
                mutableStatus.update { it.copy(problem = Problem.STORAGE) }
            } finally {
                mutableStatus.update { it.copy(syncing = false) }
            }
            covered = covers
        }
    }

    /**
     * Has the sync start over when the store has assets from before their server knew collections and it does by now.
     * One that does not is asked again after every sync, as it may be brought up to date any time.
     */
    private suspend fun beginsAnew(): Boolean {
        if (!withContext(Dispatchers.IO) { mirror.lacksTraits() }) return false
        val tells =
            try {
                unlessMissing { api.get<JsonElement>("api/collections", mapOf("scope" to Scope.ALL.key)) } != null
            } catch (e: ApiException) {
                if (e is ApiException.Unreachable) throw e
                // That it cannot say now is no reason to call the sync that worked a failure.
                return false
            }
        withContext(Dispatchers.IO) {
            if (tells) mirror.beginResync()
            if (mirror.keepTellsCollections(tells)) revision.update { it + 1 }
        }
        return tells
    }

    /** Applies page after page. Each is applied with its cursor, so a sync that stops goes on from there. */
    private suspend fun pull(sync: Long) {
        while (true) {
            val cursor = withContext(Dispatchers.IO) { mirror.cursor() }
            val page =
                try {
                    api.get<SyncPage>("api/sync", buildMap { cursor?.let { put("after", it) } })
                } catch (e: ApiException.Refused) {
                    // Without a cursor the server has nothing to refuse, so then it is an error like any other.
                    if (e.code != "resync_required" || cursor == null) throw e
                    withContext(Dispatchers.IO) { mirror.beginResync() }
                    continue
                }
            // Most syncs bring nothing, and a large timeline is not read again for that.
            withContext(Dispatchers.IO) {
                val changed = mirror.apply(page, sync)
                if (changed.removedFaces) dropFacePictures()
                if (changed.people) peopleRevision.update { it + 1 }
                if (changed.library) revision.update { it + 1 }
            }
            if (!page.hasMore) return
        }
    }

    /** Counts how often the store was brought up to date. */
    private val refreshed = MutableStateFlow(0L)

    /** What guests sent to the user's albums. */
    public val guests: Guests = Guests(api, requests, refreshed)

    /**
     * Fetches the list of albums, and what is in those the user changed, before the sync that lets go of the changes on
     * top.
     */
    private suspend fun fetchAlbums() =
        beside {
            val told = api.get<List<ToldAlbum>>("api/albums")
            withContext(Dispatchers.IO) { settle(database.write { keepAlbums(it, told, userId) }) }
            withContext(Dispatchers.IO) { database.look(::albumsWithSentEntries) }.forEach { read(it) }
        }

    /** Fetches the pins, which one server knows and an older one does not, before the sync lets go of the changes on top. */
    private suspend fun fetchPins() =
        beside {
            val told = unlessMissing { api.get<JsonArray>("api/pins") }
            val isNews = withContext(Dispatchers.IO) { database.write { keepPins(it, told) } }
            if (isNews) revision.update { it + 1 }
        }

    /** Has [fetch] get what the sync does not bring. Without an answer that stays as it was; it is no reason not to sync. */
    private suspend fun beside(fetch: suspend () -> Unit) {
        try {
            fetch()
        } catch (e: ApiException) {
            if (e is ApiException.Unreachable || (e is ApiException.Refused && e.code == "unauthenticated")) throw e
        }
    }

    private fun settle(kept: Kept) {
        if (kept.removed) dropSharedPictures()
        if (kept.changed) revision.update { it + 1 }
    }

    /**
     * Keeps what is in the [album] with this id up to date for as long as this is collected, as far as the sync does
     * not bring it, also in which [order] things came into it if it is shown by that. Tells after each time what went
     * wrong, or null.
     */
    public fun reading(
        album: String,
        order: AlbumOrder = AlbumOrder.OLDEST,
    ): Flow<ApiException?> =
        flow {
            openAlbums += album
            try {
                refreshed.collect {
                    val started = TimeSource.Monotonic.markNow()
                    val problem =
                        try {
                            answered {
                                read(album)
                                if (order == AlbumOrder.ADDED) readAdded(album)
                            }
                            null
                        } catch (e: ApiException) {
                            e
                        }
                    emit(problem)
                    // While photos are imported the server tells of changes all the time.
                    delay(maxOf(LEAST_PAUSE, started.elapsedNow() * 4))
                }
            } finally {
                openAlbums -= album
            }
        }

    /** Reads again what changed in albums that were read before and are not open. */
    private suspend fun readOutdated() {
        try {
            withContext(Dispatchers.IO) { database.look { outdatedAlbums(it, System.currentTimeMillis()) } }
                .filterNot(openAlbums::contains)
                .forEach { read(it) }
        } catch (_: ApiException) {
            // They stay outdated, and the next sync asks for them again.
        } catch (_: SQLiteException) {
            mutableStatus.update { it.copy(problem = Problem.STORAGE) }
        }
    }

    /** Reads what is in an [album] from the server unless the sync brings all of it. */
    private suspend fun read(album: String) =
        withContext(Dispatchers.IO) {
            readings.computeIfAbsent(album) { Mutex() }.withLock {
                if (!database.look { isBeyondSync(it, album) }) return@withLock
                val reading = AlbumReading(album, userId)
                var offset = 0
                while (true) {
                    val page = entriesOf(album, offset) ?: return@withLock
                    settle(database.write { reading.keep(it, page.items) } ?: return@withLock)
                    offset += page.items.size
                    if (!page.hasMore || page.items.isEmpty()) break
                }
                settle(database.write { reading.finish(it, System.currentTimeMillis()) })
            }
        }

    /** Reads in which order things came into an [album], of which [read] knows what they are. */
    private suspend fun readAdded(album: String) =
        withContext(Dispatchers.IO) {
            if (!database.look { isBeyondSync(it, album) }) return@withContext
            val ids = ArrayList<String>()
            while (true) {
                val page = entriesOf(album, offset = ids.size, AlbumOrder.ADDED) ?: return@withContext
                page.items.mapNotNullTo(ids) { it.asset.picture?.id ?: it.asset.id }
                if (!page.hasMore || page.items.isEmpty()) break
            }
            if (database.write { keepAdded(it, album, ids) }) revision.update { it + 1 }
        }

    /** A page of what is in an [album]; null when it is not there for the user any more, which the store then forgets. */
    private suspend fun entriesOf(
        album: String,
        offset: Int,
        order: AlbumOrder = AlbumOrder.OLDEST,
    ): ToldEntries? =
        try {
            val query =
                buildMap {
                    put("offset", "$offset")
                    put("limit", "$ENTRY_PAGE")
                    if (order != AlbumOrder.OLDEST) put("order", order.text)
                }
            api.get<ToldEntries>("api/albums/$album/assets", query)
        } catch (e: ApiException.Refused) {
            if (e.code != "album_not_found") throw e
            database.write { forgetAlbum(it, album) }
            settle(Kept(changed = true, removed = true))
            null
        }

    private fun report(e: ApiException) {
        mutableStatus.update {
            when {
                e is ApiException.Refused && e.code == "unauthenticated" -> it.copy(signedOut = true)

                e is ApiException.Unreachable -> it.copy(problem = Problem.OFFLINE)

                // Not a problem: the user has as many streams open as the server allows, or somebody else was quicker.
                e is ApiException.Refused && e.code in setOf("too_many_streams", PHOTOS_CHANGED) -> it

                else -> it.copy(problem = Problem.SERVER)
            }
        }
    }

    /** Stops everything. The files stay for the next time the user is signed in. */
    override fun close() {
        scope.cancel()
        media.close()
        database.close()
    }

    public companion object {
        private val LEAST_PAUSE = 200.milliseconds

        /** Between asking for a picture that is being made, longer each time. */
        private val FIRST_PAUSE = 500.milliseconds
        private val LONGEST_PAUSE = 10.seconds
        private const val MOST_TRIES = 12

        /** A stream that stayed open this long worked, so the next try waits no longer than after the first failure. */
        private val HEALTHY = 60.seconds

        /** How long to wait for queued changes to reach a server that can be reached. */
        private val DELIVERY = 15.seconds

        /**
         * Opens what the phone keeps for the user [userId], in a directory of their own below [files], and below
         * [cache] what Android may delete. No one else who signs in on this phone ever reads or writes there.
         */
        public suspend fun open(
            files: File,
            cache: File,
            userId: String,
            api: ApiClient,
            painter: EditPainter,
        ): Library =
            withContext(Dispatchers.IO) {
                val name = directoryOf(userId)
                val directory = directories(files).resolve(name)
                val database = openDatabase(directory)
                val media = MediaCache(directories(cache).resolve(name))
                Library(userId, database, media, api, painter, directory, shares(cache).resolve(name))
            }

        private fun openDatabase(directory: File): Database {
            val file = storeIn(directory)
            return try {
                directory.mkdirs()
                Database(file)
            } catch (e: SQLiteException) {
                if (DAMAGED.none { e.message.orEmpty().startsWith("Error code: $it,") }) throw e
                // Nobody can read it any more, and the server still has all but changes it never got.
                directory.deleteRecursively()
                directory.mkdirs()
                Database(file)
            }
        }

        /** SQLite's codes for a file that is corrupt or not a database. */
        private val DAMAGED = listOf(11, 26)

        /** How many changes the user [userId] made that the server does not have; none in a store nobody can read. */
        internal suspend fun unsent(
            files: File,
            userId: String,
        ): Int =
            withContext(Dispatchers.IO) {
                val file = storeIn(directories(files).resolve(directoryOf(userId)))
                if (!file.exists()) return@withContext 0
                try {
                    Database(file).use { Changes(it).waiting() }
                } catch (_: SQLiteException) {
                    0
                }
            }

        private fun storeIn(directory: File) = directory.resolve("library.sqlite")

        /** Deletes what the phone keeps for anyone but the user [userId], or for everyone if that is null. */
        internal suspend fun deleteAllBut(
            files: File,
            cache: File,
            userId: String?,
        ) {
            withContext(Dispatchers.IO) {
                val kept = userId?.let(::directoryOf)
                listOf(directories(files), directories(cache), shares(cache))
                    .flatMap { it.listFiles().orEmpty().asList() }
                    .filter { it.name != kept }
                    .forEach(File::deleteRecursively)
            }
        }

        private fun directories(root: File) = root.resolve("libraries")

        private fun shares(cache: File) = cache.resolve("shared")

        /** The id comes from the server and names a directory, so it must be one. */
        private fun directoryOf(userId: String) = UUID.fromString(userId).toString()
    }
}

/** The name of the file in a `Content-Disposition` header; null when the answer is no download. */
private fun attachmentName(header: String?): String? =
    header
        ?.takeIf { it.startsWith("attachment", ignoreCase = true) }
        ?.substringAfter("filename=", "")
        ?.substringBefore(';')
        ?.trim('"', ' ')
        // The server names it after the photo's id, and nothing else may name a file here.
        ?.takeIf { FILE_NAME.matches(it) }

private val FILE_NAME = Regex("[0-9A-Za-z-]+(\\.[0-9A-Za-z]+)?")
