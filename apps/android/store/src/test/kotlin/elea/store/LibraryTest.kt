package elea.store

import androidx.sqlite.execSQL
import elea.core.ApiClient
import elea.core.ApiException
import elea.core.Area
import elea.core.PhotoEdit
import elea.media.CAMERA_FOLDER
import elea.media.Clock
import elea.media.FakePhone
import elea.media.hashed
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flowOf
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import mockwebserver3.Dispatcher
import mockwebserver3.MockResponse
import mockwebserver3.MockWebServer
import mockwebserver3.RecordedRequest
import okhttp3.HttpUrl
import okhttp3.OkHttpClient
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.time.LocalDate
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.time.Duration.Companion.seconds

class LibraryTest {
    @get:Rule
    val folder = TemporaryFolder()

    private val cache by lazy { folder.newFolder() }

    private val server = MockWebServer()

    /** The cursors asked for, in order; null for a sync from the start. */
    private val asked = CopyOnWriteArrayList<String?>()

    /** Answers a sync from a cursor. */
    @Volatile
    private var sync: (String?) -> MockResponse = { answer(page()) }

    @Volatile
    private var events: () -> MockResponse = { answer("event: change\ndata: {\"seq\":1}\n\n") }

    @Volatile
    private var media: (String) -> MockResponse = { refusal(404, "not_ready") }

    @Before
    fun start() {
        server.dispatcher =
            object : Dispatcher() {
                override fun dispatch(request: RecordedRequest): MockResponse =
                    when (request.url.encodedPath) {
                        "/api/sync" -> {
                            val cursor = request.url.queryParameter("after")
                            asked += cursor
                            sync(cursor)
                        }

                        "/api/events" -> {
                            events()
                        }

                        "/api/albums",
                        "/api/guest-files",
                        "/api/libraries/shared/invitations",
                        "/api/me/notices",
                        "/api/me/notice-settings",
                        "/api/pins",
                        -> {
                            refusal(404, "not_found")
                        }

                        else -> {
                            media(request.url.encodedPath)
                        }
                    }
            }
        server.startOnLoopback()
    }

    @After
    fun stop() = server.close()

    private fun answer(body: String) = MockResponse.Builder().body(body).build()

    private fun image(content: String) = answer(content).newBuilder().addHeader("Content-Type", "image/jpeg").build()

    private fun refusal(
        status: Int,
        code: String,
    ) = MockResponse
        .Builder()
        .code(status)
        .body("""{"error":"$code","message":""}""")
        .build()

    private fun test(
        user: String = ME,
        block: suspend (Library) -> Unit,
    ) = runBlocking {
        val api = ApiClient(OkHttpClient(), server.url("/"), "secret")
        Library.open(folder.root, cache, user, api, WritingPainter).use { withTimeout(20.seconds) { block(it) } }
    }

    private suspend fun Library.count() = timeline(TimelineView.LIBRARY).first().size

    @Test
    fun `a first sync applies page after page`() =
        test { library ->
            sync = { cursor ->
                when (cursor) {
                    null -> answer(page(assets = listOf(asset(1)), cursor = "1", hasMore = true))
                    "1" -> answer(page(cursor = "2", hasMore = true))
                    else -> answer(page(assets = listOf(asset(2)), cursor = "3"))
                }
            }
            assertFalse(library.status.value.complete)

            library.refresh()

            assertEquals(2, library.count())
            assertEquals(SyncStatus(complete = true), library.status.value)
            library.refresh()
            assertEquals(listOf(null, "1", "2", "3"), asked)
        }

    @Test
    fun `memories follow what arrives and what goes into the trash`() =
        test { library ->
            sync = { answer(page(assets = listOf(asset(1, taken = "2024-05-01T12:00:00")), cursor = "1")) }
            // Holds the change up, so that no answer to it changes the store again.
            media = { refusal(503, "unavailable") }
            val counts = Channel<List<Int>>(Channel.UNLIMITED)
            val memories = library.memories(LocalDate.of(2026, 5, 1), Scope.ALL)
            coroutineScope {
                val following = launch { memories.collect { counts.send(it.map(Memory::count)) } }
                assertEquals(emptyList<Int>(), counts.receive())

                library.refresh()
                assertEquals(listOf(1), counts.receive())

                val opened = library.memory(LocalDate.of(2026, 5, 1), 2024, Scope.ALL).first()
                library.change(Change.TRASH, longArrayOf(opened.key(0)))
                assertEquals(emptyList<Int>(), counts.receive())
                following.cancel()
            }
        }

    @Test
    fun `a sync that broke off goes on from the last page applied, also after a restart`() {
        test { library ->
            sync = { cursor ->
                if (cursor ==
                    null
                ) {
                    answer(page(assets = listOf(asset(1)), cursor = "1", hasMore = true))
                } else {
                    refusal(500, "internal")
                }
            }
            library.refresh()

            assertEquals(1, library.count())
            assertEquals(SyncStatus(problem = Problem.SERVER), library.status.value)
        }
        test { library ->
            sync = { answer(page(assets = listOf(asset(2)), cursor = "2")) }
            assertFalse(library.status.value.complete)
            library.refresh()
            assertEquals(2, library.count())
        }
        test { library -> assertTrue(library.status.value.complete) }
        assertEquals(listOf(null, "1", "1"), asked)
    }

    @Test
    fun `reading everything again for an update keeps pictures and changes, however often it breaks off`() {
        val german = PlaceNames("München", "Bayern")
        val both = listOf(asset(1, city = "Munich"), asset(2, city = "Munich"))
        val pictures = CopyOnWriteArrayList<String>()
        val commands = CopyOnWriteArrayList<String>()
        test { library ->
            sync = { answer(page(assets = both, cursor = "end")) }
            media =
                { path ->
                    if (path == "/api/commands") refusal(503, "unavailable") else image(path).also { pictures += path }
                }
            library.refresh()
            val timeline = library.timeline(TimelineView.LIBRARY).first()
            (0..1).forEach { library.image(timeline.key(it), Rendition.THUMBNAIL) }
            library.change(Change.FAVOURITE, longArrayOf(timeline.key(0)))
        }
        // As the update leaves the store.
        Database(folder.root.walk().single { it.name == "library.sqlite" }).use { store ->
            store.write {
                it.execSQL("UPDATE sync_state SET cursor = NULL, resyncing = 1, generation = generation + 1")
            }
        }
        asked.clear()

        suspend fun assertComplete(library: Library) {
            val timeline = library.timeline(TimelineView.LIBRARY).first()
            assertEquals(listOf(true, false), (0..1).map(timeline::isFavourite))
            assertEquals(1, library.status.value.waiting)
            assertTrue(library.status.value.complete)
            (0..1).forEach { assertTrue(library.image(timeline.key(it), Rendition.THUMBNAIL, fetch = false) != null) }
        }
        val again = (1..2).map { asset(it, city = "Munich", german = german) }
        test { library ->
            sync = { refusal(503, "unavailable") }
            library.refresh()
            assertComplete(library)
        }
        test { library ->
            sync = { cursor ->
                if (cursor == null) {
                    answer(page(assets = again.take(1), cursor = "1", hasMore = true))
                } else {
                    refusal(500, "internal")
                }
            }
            library.refresh()
            assertComplete(library)
        }
        test { library ->
            sync = { answer(page(assets = again, cursor = "2")) }
            media = { path ->
                commands += path
                answer("{}")
            }
            library.refresh()
            library.status.first { it.waiting == 0 }
            assertEquals(listOf(german), library.places(Scope.ALL).first().map { it.place.german })
            assertEquals(2, library.count())
        }
        assertEquals("each only once", 2, pictures.size)
        assertEquals("nothing but the change was asked of the server", listOf("/api/commands"), commands)
        assertEquals(listOf(null, null, "1", "1"), asked.take(4))
    }

    @Test
    fun `a cursor the server cannot go on from starts a resync`() =
        test { library ->
            sync = { answer(page(assets = listOf(asset(1), asset(2)), cursor = "old")) }
            library.refresh()

            sync = { cursor ->
                if (cursor ==
                    "old"
                ) {
                    refusal(410, "resync_required")
                } else {
                    answer(page(assets = listOf(asset(2)), cursor = "new"))
                }
            }
            library.refresh()

            assertEquals(1, library.count())
            assertEquals(listOf(null, "old", null), asked)
        }

    @Test
    fun `a server that refuses even a sync from the start is a problem, not a loop`() =
        test { library ->
            sync = { refusal(410, "resync_required") }
            library.refresh()
            assertEquals(Problem.SERVER, library.status.value.problem)
            assertEquals(listOf(null), asked)
        }

    @Test
    fun `an answer that is not from Elea changes nothing`() =
        test { library ->
            sync = { answer("<html>Sign in to the Wi-Fi</html>") }
            library.refresh()
            assertEquals(Problem.SERVER, library.status.value.problem)

            sync = { answer(page(assets = listOf(asset(1, taken = "yesterday")))) }
            library.refresh()
            assertEquals(Problem.SERVER, library.status.value.problem)
            assertEquals(0, library.count())
        }

    @Test
    fun `offline keeps what is there and says so`() =
        test { library ->
            sync = { answer(page(assets = listOf(asset(1)))) }
            library.refresh()
            server.close()
            library.refresh()
            assertEquals(SyncStatus(complete = true, problem = Problem.OFFLINE), library.status.value)
            assertEquals(1, library.count())
        }

    @Test
    fun `space is freed up only as the server confirms it`() =
        test { library ->
            val content = "a.jpg".encodeToByteArray()
            val sha256 = content.inputStream().hashed { }.sha256
            val file = resource(0x1001, sha256 = sha256, size = content.size)
            sync = { answer(page(assets = listOf(asset(1, taken = "2020-05-01T12:00:00", resources = listOf(file))))) }
            library.refresh()
            val phone = FakePhone(Clock())
            phone.add("a.jpg", content, taken = 0)
            library.phone.update(phone, setOf(CAMERA_FOLDER))
            val spares = library.space.spares(phone).first()

            suspend fun checked(): SpaceState {
                library.space.check(phone, spares.all)
                return library.space.state.first { it is SpaceState.Asking || it is SpaceState.Done }
            }

            // As before the server could be asked.
            media = { MockResponse(405) }
            assertEquals(SpaceProblem.OLD_SERVER, (checked() as SpaceState.Done).problem)
            library.space.dismiss()
            library.space.state.first { it == SpaceState.Idle }
            media =
                { path ->
                    answer("""{"stored":["$sha256"]}""").takeIf { path == "/api/uploads/confirm" } ?: refusal(404, "")
                }
            assertEquals(1, (checked() as SpaceState.Asking).files.size)
            library.space.shown()
            library.space.returned(phone)
            library.space.state.first { it is SpaceState.Done }
            library.space.dismiss()
            library.space.state.first { it == SpaceState.Idle }

            server.close()

            assertEquals(SpaceProblem.OFFLINE, (checked() as SpaceState.Done).problem)
        }

    @Test
    fun `being signed out stops the sync for good and keeps what is there`() =
        test { library ->
            sync = { answer(page(assets = listOf(asset(1)))) }
            library.refresh()
            sync = { refusal(401, "unauthenticated") }

            library.refresh()
            library.refresh()

            assertTrue(library.status.value.signedOut)
            assertEquals(2, asked.size)
            assertEquals(1, library.count())
            // Nothing to follow any more, so this returns.
            library.follow(flowOf(Unit))
        }

    @Test
    fun `only one sync runs at a time, and one asked for meanwhile runs after it`() =
        test { library ->
            val arrived = CountDownLatch(1)
            val go = CountDownLatch(1)
            sync = {
                arrived.countDown()
                go.await()
                answer(page(cursor = "1"))
            }
            coroutineScope {
                launch(Dispatchers.IO) { library.refresh() }
                withContext(Dispatchers.IO) { arrived.await() }
                // Undispatched, each has asked once this returns.
                repeat(5) { launch(start = CoroutineStart.UNDISPATCHED) { library.refresh() } }
                assertEquals(1, asked.size)
                go.countDown()
            }

            assertEquals(2, asked.size)
        }

    @Test
    fun `a change on the server arrives while the library is followed`() =
        test { library ->
            val changed = AtomicBoolean()
            // The stream may open before the first sync.
            sync = { cursor ->
                when {
                    cursor == null -> answer(page(assets = listOf(asset(1)), cursor = "1"))
                    changed.get() -> answer(page(assets = listOf(asset(2)), cursor = "2"))
                    else -> answer(page(cursor = cursor))
                }
            }
            events = {
                changed.set(true)
                answer("event: change\ndata: {\"seq\":2}\n\n")
            }
            withContext(Dispatchers.Default) {
                val following = launch { library.follow(flowOf(Unit)) }
                library.timeline(TimelineView.LIBRARY).first { it.size == 2 }
                following.cancel()
            }
        }

    @Test
    fun `another network is worth a new try at once`() =
        test { library ->
            sync = { refusal(503, "unavailable") }
            events = { refusal(503, "unavailable") }
            val networks = MutableStateFlow(0)
            withContext(Dispatchers.Default) {
                val following = launch { library.follow(networks) }
                library.status.first { it.problem != null && !it.syncing }
                // Long enough into the backoff that only the network explains a sync now.
                while (asked.size < 3) delay(20)
                sync = { answer(page(assets = listOf(asset(1)))) }
                networks.value = 1
                withTimeout(1.seconds) { library.status.first { it.complete } }
                following.cancel()
            }
        }

    @Test
    fun `following ends when the server signs the device out`() =
        test { library ->
            events = { refusal(401, "unauthenticated") }
            library.follow(flowOf(Unit))
            assertTrue(library.status.value.signedOut)
        }

    @Test
    fun `an image is fetched once per version`() =
        test { library ->
            sync = { answer(page(assets = listOf(asset(1)))) }
            library.refresh()
            val key = library.timeline(TimelineView.LIBRARY).first().key(0)
            assertNull("the server has not made it", library.image(key, Rendition.THUMBNAIL))

            val paths = CopyOnWriteArrayList<String>()
            media = { path -> image("image ${paths.size}").also { paths += path } }
            assertNull(library.image(key, Rendition.THUMBNAIL, fetch = false))
            repeat(2) { assertEquals("image 0", library.image(key, Rendition.THUMBNAIL)?.readText()) }
            assertEquals("image 1", library.image(key, Rendition.PREVIEW)?.readText())

            sync = { answer(page(assets = listOf(asset(1, thumbhash = "AQID")))) }
            library.refresh()
            assertEquals("image 2", library.image(key, Rendition.THUMBNAIL)?.readText())
            assertEquals(listOf("thumbnail", "preview", "thumbnail").map { "/api/assets/${id(1)}/$it" }, paths)
        }

    @Test
    fun `an image that cannot be had says why`() =
        test { library ->
            sync = { answer(page(assets = listOf(asset(1)))) }
            library.refresh()
            val key = library.timeline(TimelineView.LIBRARY).first().key(0)
            assertNull("an asset that left the library", library.image(4711, Rendition.THUMBNAIL))

            media = { refusal(500, "internal") }
            assertThrows(ApiException.Refused::class.java) { runBlocking { library.image(key, Rendition.THUMBNAIL) } }
            media = { answer("<html>Sign in to this network</html>") }
            assertThrows(ApiException.Unexpected::class.java) {
                runBlocking { library.image(key, Rendition.THUMBNAIL) }
            }
            assertFalse(library.status.value.signedOut)
            media = { refusal(401, "unauthenticated") }
            assertThrows(ApiException.Refused::class.java) { runBlocking { library.image(key, Rendition.THUMBNAIL) } }
            assertTrue(library.status.value.signedOut)
        }

    @Test
    fun `no user ever sees what another one had`() {
        sync = { answer(page(assets = listOf(asset(1)))) }
        test(ME) { it.refresh() }

        val other = id(9)
        test(other) { library ->
            assertEquals(0, library.count())
            assertFalse(library.status.value.complete)
            library.refresh()
            File(library.shared, "1").mkdirs()
        }
        assertEquals("the other one starts without a cursor", listOf(null, null), asked)

        runBlocking { Library.deleteAllBut(folder.root, cache, ME) }
        test(ME) { assertEquals(1, it.count()) }
        test(other) { library ->
            assertEquals(0, library.count())
            assertFalse("what was handed to other apps is gone too", library.shared.exists())
        }
    }

    @Test
    fun `a user id that is none names no directory`() {
        listOf("../../elsewhere", "", "me").forEach { user ->
            assertThrows(user, IllegalArgumentException::class.java) { test(user) {} }
        }
    }

    /** Syncs one asset and says its key. */
    private suspend fun Library.with(asset: String): Long {
        sync = { answer(page(assets = listOf(asset), users = listOf(user()), libraries = listOf(library()))) }
        refresh()
        return timeline(TimelineView.LIBRARY).first().key(0)
    }

    @Test
    fun `an original is that of the file the asset shows, and is fetched once`() =
        test { library ->
            val files = listOf(resource(1), resource(2, "fullSizePhoto"), resource(3, "adjustmentData"))
            val key = library.with(asset(7, resources = files))
            val paths = CopyOnWriteArrayList<String>()
            media = { path -> image("original").also { paths += path } }

            repeat(2) { assertEquals("original", library.image(key, Rendition.ORIGINAL)?.readText()) }

            assertEquals(listOf("/api/assets/${id(7)}/resources/${id(2)}/original"), paths)
        }

    @Test
    fun `an original is saved whole or not at all`() =
        test { library ->
            val asset =
                checkNotNull(library.asset(library.with(asset(1, resources = listOf(resource(1, size = 5))))).first())
            val target = File(folder.newFolder(), "IMG_1.HEIC")
            val told = CopyOnWriteArrayList<Long>()
            media = { answer("bytes") }
            assertTrue(library.save(asset, target) { told += it })
            assertEquals("bytes", target.readText())
            assertEquals(5L, told.last())

            media = { answer("<html>Sign in to the Wi-Fi</html>") }
            assertThrows(ApiException.Unexpected::class.java) { runBlocking { library.save(asset, target) {} } }
            assertFalse(target.exists())
            media = { refusal(404, "asset_not_found") }
            assertFalse(library.save(asset, target) {})
            assertFalse(target.exists())
            media = { answer("bytes") }
            val nowhere = File(folder.root, "missing/IMG_1.HEIC")
            assertThrows(NoRoom::class.java) { runBlocking { library.save(asset, nowhere) {} } }
        }

    @Test
    fun `an original the phone has already is saved without the server`() =
        test { library ->
            val asset = checkNotNull(library.asset(library.with(asset(1))).first())
            media = { image("original") }
            library.image(asset.key, Rendition.ORIGINAL)
            media = { refusal(500, "internal") }
            val target = File(folder.newFolder(), "IMG_1.HEIC")
            assertTrue(library.save(asset, target) {})
            assertEquals("original", target.readText())
        }

    @Test
    fun `an asset tells of its changes and that it is gone`() =
        test { library ->
            val key = library.with(asset(1, city = "Köln"))
            val first = library.asset(key).first()
            assertEquals("Köln", first?.place?.city)
            assertEquals("Anna", first?.contributor)
            assertNull(library.asset(4711).first())

            sync = { answer(page(tombstones = listOf(gone("asset", id(1))), cursor = "2")) }
            library.refresh()

            assertNull(library.asset(key).first { it == null })
        }

    @Test
    fun `metadata comes from the server alone`() =
        test { library ->
            val key = library.with(asset(1))
            media = { answer("""{"id":"x","camera":{"make":"Canon"},"location":{"latitude":1.5,"longitude":-2}}""") }
            assertEquals(Metadata(Camera(make = "Canon"), Coordinates(1.5, -2.0)), library.metadata(key))
            media = {
                answer(
                    """{"faces":[{"id":"a","left":0,"suggestion":{"id":"b","name":"Ada","hidden":false}},{"id":"c"}]}""",
                )
            }
            val guessed = listOf(GuessedFace("a", Guess("b", "Ada")), GuessedFace("c"))
            assertEquals(Metadata(faces = guessed), library.metadata(key))

            media = { refusal(404, "asset_not_found") }
            assertNull(library.metadata(key))
            media = { refusal(500, "internal") }
            assertThrows(ApiException.Refused::class.java) { runBlocking { library.metadata(key) } }
        }

    @Test
    fun `a video has an address of its light version and one of the best`() =
        test { library ->
            val key = library.with(asset(1, kind = "video"))
            val codecs = setOf(VideoCodec.H264, VideoCodec.AAC)
            var asked = emptyList<HttpUrl>()
            val refuse = { address: HttpUrl, _: String? ->
                asked = asked + address
                VideoAnswer(404, null, null)
            }

            library.video(key, codecs)?.open({}, {}, refuse)
            library.video(key, codecs, original = true)?.open({}, {}, refuse)

            assertEquals(setOf("/api/assets/${id(1)}/video"), asked.map { it.encodedPath }.toSet())
            assertEquals(listOf("light", null, null), asked.map { it.queryParameter("quality") })
            assertEquals(setOf("h264,aac"), asked.map { it.queryParameter("codecs") }.toSet())
            assertNull(library.video(4711, codecs))
        }

    @Test
    fun `only the light version of a video stands in for an original`() =
        test { library ->
            val key = library.with(asset(1, kind = "video"))
            var isHeavy = true
            media =
                { answer("v").newBuilder().apply { if (isHeavy) addHeader("Elea-Has-Light-Version", "?1") }.build() }
            val there = { _: HttpUrl, _: String? -> VideoAnswer(206, "a", null) }
            val light = checkNotNull(library.video(key, emptySet()))
            val original = checkNotNull(library.video(key, emptySet(), original = true))
            assertFalse("nothing plays", library.standsInForOriginal(light))
            light.open({}, {}, there)
            original.open({}, {}, there)

            assertTrue(library.standsInForOriginal(light))
            assertFalse(library.standsInForOriginal(original))
            isHeavy = false
            assertFalse("it is light itself", library.standsInForOriginal(light))
            server.close()
            assertFalse("nobody can tell", library.standsInForOriginal(light))
        }

    @Test
    fun `a look somebody else's edit overtook is laid on again by the server, without a problem`() =
        test { library ->
            val key = library.with(asset(1))
            val tries = CopyOnWriteArrayList<String>()
            media =
                { path ->
                    tries += path
                    if (tries.size == 1) refusal(409, "photos_changed") else answer("{}")
                }
            val before = checkNotNull(library.unstyled(key))
            val style = """{"adjustments":{"contrast":20.0},"strength":100.0}"""
            val colour = """{"adjustments":{"contrast":20.0},"style":$style}"""
            val restyling = library.restyle(listOf(Restyled(before, colour)), style)
            assertEquals(1, (restyling as? Restyling.Done)?.undo?.count)
            library.status.first { it.waiting == 0 }
            assertEquals(listOf("/api/commands", "/api/commands"), tries)
            assertEquals(
                colour,
                library
                    .asset(key)
                    .first()
                    ?.edit
                    ?.colour,
            )
        }

    @Test
    fun `an edit says that there is no perspective and no mask only to a server that knows them`() =
        test { library ->
            val keys = longArrayOf(library.with(asset(1)))
            val crop = PhotoEdit(crop = Area(0.0, 0.0, 0.5, 1.0))
            val editing = ArrayDeque(listOf(null, 2, 3, 4))
            val infos = CopyOnWriteArrayList<String>()
            media = { path ->
                if (path == "/api/server") {
                    infos += path
                    editing.removeFirst()?.let {
                        answer("""{"version":"1","needsSetup":false,"passkeys":true,"editing":$it}""")
                    } ?: refusal(404, "not_found")
                } else {
                    answer("{}")
                }
            }

            suspend fun sent(turns: Int): JsonObject {
                val edit = crop.copy(quarterTurns = turns)
                val step = """{"edit":{"perspective":{},"masks":[]},"name":null}"""
                library.edit(EditChange.Set(edit, """{"adjustments":{}}""", steps = "[$step,$step]"), keys)
                library.status.first { it.waiting == 0 }
                val command = generateSequence { server.takeRequest() }.first { it.url.encodedPath == "/api/commands" }
                val request = Json.parseToJsonElement(checkNotNull(command.body).utf8()).jsonObject
                return request.getValue("command").jsonObject
            }

            fun said(command: JsonObject) =
                (listOf(command) + command.getValue("steps").jsonArray.map { it.jsonObject })
                    .map { it.getValue("edit").jsonObject }
                    .map { "${it["perspective"]} ${it["masks"]}" }

            assertEquals("it would refuse the edit", List(3) { "null null" }, said(sent(1)))
            assertEquals("asked again when it did not say", 2, infos.size)
            assertEquals("it was updated", List(3) { "{} null" }, said(sent(2)))
            assertEquals("and again", List(3) { "{} []" }, said(sent(3)))
            assertEquals(List(3) { "{} []" }, said(sent(0)))
            assertEquals("known by now", 4, infos.size)
        }

    @Test
    fun `copied light and colour are pasted, and are gone for who signs in next`() {
        test { library ->
            val keys = longArrayOf(library.with(asset(1)))
            val colour = """{"adjustments":{"contrast":20.0}}"""
            assertFalse("it has none", library.copyColour(keys))
            assertNull("nothing was copied", library.pasteColour(keys))
            assertEquals(null to 0, library.copiedColour.value to library.status.value.waiting)

            library.edit(EditChange.Set(PhotoEdit.NONE, colour), keys)
            assertTrue(library.copyColour(keys))
            library.edit(EditChange.Reset, keys)
            assertFalse(library.copyColour(keys))
            assertEquals("the last copy stays", colour, library.copiedColour.value)

            val undo = checkNotNull(library.pasteColour(keys)?.undo)
            assertEquals(
                colour,
                library
                    .asset(keys.single())
                    .first()
                    ?.edit
                    ?.colour,
            )
            assertEquals("nothing left to change", null, checkNotNull(library.pasteColour(keys)).undo)
            library.undo(undo)
            assertNull(library.asset(keys.single()).first()?.edit)
        }
        test(id(9)) { assertNull(it.copiedColour.value) }
    }

    @Test
    fun `a search asks the server and passes on why it does not search`() =
        test { library ->
            media = { answer("""{"assets":[{"id":"b","libraryId":"l"},{"id":"a"}],"total":7}""") }
            val page = library.search(SearchQuery("dog"), 0, 2)
            assertEquals(listOf("b", "a") to 7, page.ids to page.total)

            for ((status, code) in listOf(
                409 to "search_disabled",
                409 to "search_not_ready",
                503 to "search_unavailable",
            )) {
                media = { refusal(status, code) }
                val refusal =
                    assertThrows(ApiException.Refused::class.java) {
                        runBlocking { library.search(SearchQuery("dog"), 0, 2) }
                    }
                assertEquals(code, refusal.code)
            }
            assertFalse(library.status.value.signedOut)
            media = { refusal(401, "unauthenticated") }
            assertThrows(ApiException::class.java) { runBlocking { library.search(SearchQuery("dog"), 0, 2) } }
            assertTrue(library.status.value.signedOut)
        }

    @Test
    fun `searches are remembered until the account is gone`() {
        test { library ->
            library.rememberSearch("dog")
            library.rememberSearch("cat")
            library.forgetSearch("dog")
            assertEquals(listOf("cat"), library.recentSearches.first())
        }
        test { assertEquals(listOf("cat"), it.recentSearches.first()) }
        test(id(9)) { assertEquals(emptyList<String>(), it.recentSearches.first()) }

        runBlocking { Library.deleteAllBut(folder.root, cache, null) }
        test { assertEquals(emptyList<String>(), it.recentSearches.first()) }
    }

    @Test
    fun `a map tile comes from the server once a day, and an old one shows when there is no other`() =
        test { library ->
            val asked = CopyOnWriteArrayList<String>()
            media = { path -> image("map").also { asked += path } }
            val tile = Tile(3, 4, 5)
            val look = TileLook(dark = true, german = true)
            assertNull(library.tile(tile, look, fetch = false))
            repeat(2) { assertEquals("map", library.tile(tile, look)?.readText()) }
            assertEquals(listOf("/api/map/tiles/3/4/5"), asked)
            val address = generateSequence { server.takeRequest(0, TimeUnit.SECONDS) }.last().url
            assertEquals("theme=dark&language=de&scale=2", address.encodedQuery)

            checkNotNull(library.tile(tile, look)).setLastModified(System.currentTimeMillis() - 2 * 86_400_000L)
            assertNull("the server may have a newer one", library.tile(tile, look, fetch = false))
            media = { image("new") }
            assertEquals("new", library.tile(tile, look)?.readText())

            checkNotNull(library.tile(tile, look)).setLastModified(System.currentTimeMillis() - 2 * 86_400_000L)
            media = { refusal(502, "map_unavailable") }
            assertEquals("new", library.tile(tile, look)?.readText())
            assertThrows(ApiException.Refused::class.java) { runBlocking { library.tile(Tile(3, 0, 0), look) } }
            media = { answer("<html>Sign in to the Wi-Fi</html>") }
            assertThrows(ApiException.Unexpected::class.java) { runBlocking { library.tile(Tile(3, 0, 0), look) } }
        }

    @Test
    fun `knows which files it holds, and where`() =
        test { library ->
            val (mine, both, gone, clip) = List(4) { "%064x".format(0xf0 + it) }
            val trashed = "2024-06-02T00:00:00Z"
            val live =
                asset(
                    6,
                    resources = listOf(resource(0x1006), resource(0x2006, role = "live_video", sha256 = clip)),
                )
            val assets =
                listOf(
                    asset(1, sha256 = mine),
                    asset(2, sha256 = mine, trashedAt = trashed),
                    asset(3, sha256 = both),
                    asset(4, sha256 = both, library = SHARED),
                    asset(5, sha256 = gone, trashedAt = trashed),
                    live,
                )
            sync = { answer(page(assets = assets, libraries = listOf(library(), library(SHARED, "shared")))) }
            assertEquals(emptyMap<String, KnownFile>(), library.known(listOf(mine)))
            library.refresh()

            val unknown = "%064x".format(0xff)
            val known = library.known(listOf(unknown, mine, both, gone, clip))

            assertEquals(listOf(mine, both, gone, clip), known.keys.toList())
            assertEquals(listOf(false, true, false, false), known.values.map { it.isShared })
            assertEquals(listOf(false, false, true, false), known.values.map { it.isTrashed })
            assertEquals(emptyMap<String, KnownFile>(), library.known(emptyList()))

            // As the user sees it, not as the server does.
            library.change(Change.TRASH, longArrayOf(checkNotNull(known[clip]).key))
            assertTrue(
                library
                    .known(listOf(clip))
                    .values
                    .single()
                    .isTrashed,
            )
        }

    @Test
    fun `the history of a photo comes from the server alone`() {
        val told = """{"entries":[{"id":1,"later":true}]}"""
        test { library ->
            sync = { answer(page(assets = listOf(asset(1)))) }
            library.refresh()
            val key = library.timeline(TimelineView.LIBRARY).first().key(0)
            assertNull("it is not there", library.editHistory(key + 1))
            media = { path -> if (path == "/api/assets/${id(1)}/edits") answer(told) else refusal(404, "not_found") }
            assertEquals(told, library.editHistory(key))
            media = { refusal(404, "not_found") }
            assertThrows(ApiException.Refused::class.java) { runBlocking { library.editHistory(key) } }
            server.close()
            assertThrows(ApiException.Unreachable::class.java) { runBlocking { library.editHistory(key) } }
        }
    }
}
