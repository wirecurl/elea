package elea.store

import elea.core.ApiClient
import elea.core.ApiException
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import mockwebserver3.Dispatcher
import mockwebserver3.MockResponse
import mockwebserver3.MockWebServer
import mockwebserver3.RecordedRequest
import okhttp3.OkHttpClient
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.CopyOnWriteArrayList
import kotlin.time.Duration.Companion.seconds

private val Videos = Pin.OfCollection(PhotoCollection.VIDEOS)
private val Raw = Pin.OfCollection(PhotoCollection.RAW)
private val Trip = Pin.OfAlbum(id(0x20))
private val Mia = Pin.OfPerson(id(0x30))
private val Bern = Pin.OfPlace(placeOf("Bern"))

/** The pins on their own, as the server last told them and with the queue on top. */
class PinsTest {
    @get:Rule
    val folder = TemporaryFolder()

    private lateinit var database: Database
    private lateinit var changes: Changes

    @Before
    fun open() {
        database = Database(folder.root.resolve("library.sqlite"))
        changes = Changes(database)
    }

    @After
    fun close() = database.close()

    private fun told(vararg pins: Pin) = told(pins.joinToString(",", "[", "]") { it.json.toString() })

    private fun told(list: String) = database.write { keepPins(it, Json.parseToJsonElement(list).jsonArray) }

    private fun shown() = database.look(::readPins)

    private fun sent(): JsonObject {
        val next = checkNotNull(changes.next())
        changes.sent(next.id)
        return next.command()
    }

    private fun json(text: String) = Json.parseToJsonElement(text).jsonObject

    @Test
    fun `every pin is read as it is written`() {
        val all = listOf(Pin.Favourites, Pin.Places, Videos, Trip, Mia, Bern)
        told(*all.toTypedArray())
        assertEquals(all, shown())
        assertEquals(json("""{"kind":"album","albumId":"${Trip.id}"}"""), Trip.json)
        assertEquals(json("""{"kind":"place","placeId":${Bern.id}}"""), Bern.json)
    }

    @Test
    fun `there are none to change before the server is known to have them`() {
        assertNull(shown())
        assertFalse(changes.enqueue(PinChange.Add(Videos)))
        assertNull(changes.next())

        assertTrue(told())
        assertFalse("the same is no news", told())
        assertEquals(emptyList<Pin>(), shown())
        assertTrue("gone with an older server", database.write { keepPins(it, null) })
        assertNull(shown())
    }

    @Test
    fun `changes show at once and go out one by one`() {
        told(Videos, Raw)
        assertTrue(changes.enqueue(PinChange.Add(Trip)))
        assertTrue(changes.enqueue(PinChange.Move(Trip, before = Videos)))
        assertTrue(changes.enqueue(PinChange.Remove(Raw)))
        assertTrue(changes.enqueue(PinChange.Move(Trip, before = null)))

        assertEquals(listOf(Videos, Trip), shown())
        assertEquals(4, changes.waiting())
        assertEquals(json("""{"type":"pin","pin":${Trip.json}}"""), sent())
        assertEquals(json("""{"type":"movePin","pin":${Trip.json},"before":${Videos.json}}"""), sent())
        assertEquals(json("""{"type":"unpin","pin":${Raw.json}}"""), sent())
        assertEquals(json("""{"type":"movePin","pin":${Trip.json}}"""), sent())
        assertNull(changes.next())
    }

    @Test
    fun `what changes nothing is not queued`() {
        told(Videos, Raw)
        for (change in listOf(
            PinChange.Add(Videos),
            PinChange.Remove(Trip),
            PinChange.Move(Trip, before = Videos),
            PinChange.Move(Videos, before = Raw),
            PinChange.Move(Raw, before = null),
            PinChange.Move(Raw, before = Raw),
        )) {
            assertFalse("$change", changes.enqueue(change))
        }
        assertEquals(0, changes.waiting())
    }

    @Test
    fun `changes on two devices both count`() {
        told(Videos)
        changes.enqueue(PinChange.Add(Trip))
        changes.enqueue(PinChange.Move(Trip, before = Videos))

        told(Raw, Videos)
        assertEquals(listOf(Raw, Trip, Videos), shown())
        told(Raw)
        assertEquals("what it was to be before is gone", listOf(Raw, Trip), shown())
    }

    @Test
    fun `what only a later app knows stays where it is`() {
        val later = """{"kind":"trip","tripId":"t"}"""
        told("""[$later,${Videos.json},{"kind":"collection","collection":"later"},${Raw.json},7]""")
        assertEquals(listOf(Videos, Raw), shown())

        changes.enqueue(PinChange.Move(Raw, before = Videos))
        assertEquals(listOf(Raw, Videos), shown())
    }

    @Test
    fun `a refused change is undone and told`() {
        told(Videos)
        changes.enqueue(PinChange.Add(Trip))
        changes.enqueue(PinChange.Add(Raw))

        assertEquals("too_many_pins", changes.refused(checkNotNull(changes.next()), "too_many_pins")?.code)
        assertEquals(listOf(Videos, Raw), shown())
    }
}

/** The pins of a library that follows a server. */
class LibraryPinsTest {
    @get:Rule
    val folder = TemporaryFolder()

    private val server = MockWebServer()
    private val answers = ConcurrentHashMap<String, String>()
    private val sent = CopyOnWriteArrayList<JsonObject>()

    @Volatile
    private var isDown = false

    @Before
    fun start() {
        server.dispatcher =
            object : Dispatcher() {
                override fun dispatch(request: RecordedRequest): MockResponse {
                    if (isDown) return MockResponse.Builder().code(503).build()
                    val path = request.url.encodedPath
                    if (path == "/api/commands") {
                        sent += Json.parseToJsonElement(checkNotNull(request.body).utf8()).jsonObject
                    }
                    val body = answers[path]
                    return MockResponse
                        .Builder()
                        .code(if (body == null) 404 else 200)
                        .body(body ?: """{"error":"not_found","message":""}""")
                        .build()
                }
            }
        server.startOnLoopback()
        answers["/api/albums"] = "[]"
        answers["/api/commands"] = "{}"
        answers["/api/sync"] =
            page(
                libraries = listOf(library(PERSONAL, "personal")),
                assets = listOf(asset(1, favourite = true, city = "Bern"), asset(2)),
                albums = listOf(album(0x20, "Trip")),
                albumAssets = listOf(entry(0x20, 1)),
                people = listOf(person(0x30, name = "Mia"), person(0x31, name = "Ben", hidden = true)),
                faces = listOf(face(0x40, asset = 1, person = 0x30)),
            )
    }

    @After
    fun stop() = server.close()

    private fun told(vararg pins: Pin) {
        answers["/api/pins"] = pins.joinToString(",", "[", "]") { it.json.toString() }
    }

    private fun test(block: suspend (Library) -> Unit) =
        runBlocking {
            val api = ApiClient(OkHttpClient(), server.url("/"), "secret")
            Library.open(folder.root, folder.root.resolve("cache"), ME, api, WritingPainter).use {
                withTimeout(20.seconds) { block(it) }
            }
        }

    @Test
    fun `pins come with what the phone knows of them, and without what it does not show`() {
        told(
            Mia,
            Pin.Favourites,
            Trip,
            Bern,
            Raw,
            Pin.Places,
            Pin.OfAlbum(id(9)),
            Pin.OfPerson(id(0x31)),
            Pin.OfPlace(1),
        )
        test { library ->
            library.refresh()
            val pinned = checkNotNull(library.pinned(Scope.ALL).first())
            assertEquals(listOf(Mia, Pin.Favourites, Trip, Bern, Raw, Pin.Places), pinned.map { it.pin })
            assertEquals(Pinned.Favourites(1), pinned[1])
            assertEquals("Trip" to 1, (pinned[2] as Pinned.OfAlbum).album.let { it.name to it.count })
            assertEquals(1, (pinned[3] as Pinned.OfPlace).summary.count)
            assertEquals(Pinned.Places(1), pinned[5])

            val shared = checkNotNull(library.pinned(Scope.SHARED).first())
            assertEquals(listOf(Pin.Favourites, Trip, Raw, Pin.Places), shared.map { it.pin })
        }
    }

    @Test
    fun `a server without pins has none, and they outlast one out of reach`() {
        test { library ->
            library.refresh()
            assertNull(library.pins.first())
            assertNull(library.pinned(Scope.ALL).first())
            told(Videos)
            library.refresh()
            assertEquals(listOf(Videos), library.pins.first())
        }
        isDown = true
        test { library ->
            library.refresh()
            assertEquals(listOf(Videos), library.pins.first())
        }
    }

    @Test
    fun `changes made out of reach outlast a restart and go out in their order`() {
        told(Videos, Raw)
        test { it.refresh() }
        isDown = true
        test { library ->
            library.change(PinChange.Add(Trip))
            library.change(PinChange.Move(Trip, before = Videos))
            library.change(PinChange.Remove(Raw))
        }
        test { library ->
            library.refresh()
            assertEquals(listOf(Trip, Videos), library.pins.first())
            assertEquals(3, library.status.value.waiting)
            assertEquals(emptyList<JsonObject>(), sent)

            isDown = false
            told(Trip, Mia, Videos)
            library.refresh()
            library.status.first { it.waiting == 0 }
            library.refresh()
            assertEquals("the server has the last word", listOf(Trip, Mia, Videos), library.pins.first())
            assertEquals(
                listOf("pin", "movePin", "unpin"),
                sent.map { (it.getValue("command").jsonObject.getValue("type") as JsonPrimitive).content },
            )
        }
    }

    @Test
    fun `a change goes out and comes back with what others did`() {
        told()
        test { library ->
            library.refresh()
            told(Raw, Trip)
            library.change(PinChange.Add(Trip))
            assertEquals(listOf(Raw, Trip), library.pins.first { it?.size == 2 })
            library.status.first { it.waiting == 0 }
            assertEquals(json(Trip), sent.single().getValue("command"))
        }
    }

    private fun json(pin: Pin) = Json.parseToJsonElement("""{"type":"pin","pin":${pin.json}}""")
}
