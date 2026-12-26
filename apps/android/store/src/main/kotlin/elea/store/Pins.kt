package elea.store

import androidx.sqlite.SQLiteConnection
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put

/** What a user can pin to the top of their collections. */
public sealed class Pin {
    /** As the server calls it. */
    internal abstract val kind: String

    /** What tells it from others of its kind, by the name the server has for it. */
    internal open val target: Pair<String, JsonPrimitive>? get() = null

    public data object Favourites : Pin() {
        override val kind: String get() = "favourites"
    }

    /** The page of all places. */
    public data object Places : Pin() {
        override val kind: String get() = "places"
    }

    public data class OfCollection(
        val collection: PhotoCollection,
    ) : Pin() {
        override val kind: String get() = "collection"
        override val target: Pair<String, JsonPrimitive> get() = "collection" to JsonPrimitive(collection.key)
    }

    public data class OfAlbum(
        val id: String,
    ) : Pin() {
        override val kind: String get() = "album"
        override val target: Pair<String, JsonPrimitive> get() = "albumId" to JsonPrimitive(id)
    }

    public data class OfPerson(
        val id: String,
    ) : Pin() {
        override val kind: String get() = "person"
        override val target: Pair<String, JsonPrimitive> get() = "personId" to JsonPrimitive(id)
    }

    public data class OfPlace(
        val id: Long,
    ) : Pin() {
        override val kind: String get() = "place"
        override val target: Pair<String, JsonPrimitive> get() = "placeId" to JsonPrimitive(id)
    }

    internal val json: JsonObject
        get() =
            buildJsonObject {
                put("kind", kind)
                target?.let { (name, value) -> put(name, value) }
            }

    internal companion object {
        /** What a pin in the JSON of the server is of; null for something only a later app knows. */
        fun of(json: JsonElement): Pin? {
            val pin = json as? JsonObject ?: return null

            fun text(name: String) = (pin[name] as? JsonPrimitive)?.contentOrNull
            return when (text("kind")) {
                "favourites" -> {
                    Favourites
                }

                "places" -> {
                    Places
                }

                "collection" -> {
                    PhotoCollection.entries.firstOrNull { it.key == text("collection") }?.let(::OfCollection)
                }

                "album" -> {
                    text("albumId")?.let(::OfAlbum)
                }

                "person" -> {
                    text("personId")?.let(::OfPerson)
                }

                "place" -> {
                    (pin["placeId"] as? JsonPrimitive)?.longOrNull?.let(::OfPlace)
                }

                else -> {
                    null
                }
            }
        }
    }
}

/** What a user does to their pins. */
public sealed class PinChange {
    public abstract val pin: Pin

    /** Pins it after all others. */
    public data class Add(
        override val pin: Pin,
    ) : PinChange()

    public data class Remove(
        override val pin: Pin,
    ) : PinChange()

    /** Moves it right before another one, or to the end without one. */
    public data class Move(
        override val pin: Pin,
        val before: Pin?,
    ) : PinChange()
}

/** A pin with what the phone knows of it. */
public sealed class Pinned {
    public abstract val pin: Pin

    public data class Favourites(
        val count: Int,
    ) : Pinned() {
        override val pin: Pin get() = Pin.Favourites
    }

    /** The [count] is that of the places. */
    public data class Places(
        val count: Int,
    ) : Pinned() {
        override val pin: Pin get() = Pin.Places
    }

    /** What it holds is told by [Library.collections], which takes a moment to gather. */
    public data class OfCollection(
        val collection: PhotoCollection,
    ) : Pinned() {
        override val pin: Pin get() = Pin.OfCollection(collection)
    }

    public data class OfAlbum(
        val album: Album,
    ) : Pinned() {
        override val pin: Pin get() = Pin.OfAlbum(album.id)
    }

    public data class OfPerson(
        val summary: PersonSummary,
    ) : Pinned() {
        override val pin: Pin get() = Pin.OfPerson(summary.person.id)
    }

    public data class OfPlace(
        val summary: PlaceSummary,
    ) : Pinned() {
        override val pin: Pin get() = Pin.OfPlace(summary.id)
    }
}

/** Keeps what the server says is pinned, null when it knows no pins; says whether that is news. */
internal fun keepPins(
    connection: SQLiteConnection,
    told: JsonArray?,
): Boolean {
    val list = told?.toString()
    if (connection.query("SELECT list FROM pins") { it.getText(0) }.firstOrNull() == list) return false
    connection.run("DELETE FROM pins")
    if (list != null) connection.run("INSERT INTO pins (list) VALUES (?)", list)
    return true
}

/** What is pinned with the queued changes on top, in the JSON of the server; null when it knows no pins. */
private fun readAll(connection: SQLiteConnection): List<JsonElement>? {
    val told = connection.query("SELECT list FROM pins") { it.getText(0) }.firstOrNull() ?: return null
    val changes =
        connection.query(
            "SELECT field, value, name FROM changes WHERE field IN (?, ?) ORDER BY id",
            Field.PIN.text,
            Field.PIN_MOVE.text,
        ) { Triple(it.getText(0) == Field.PIN_MOVE.text, it.getLong(1) == 1L, bodyOf(it.getText(2))) }
    return changes.fold(Json.parseToJsonElement(told) as JsonArray as List<JsonElement>) { pins, (moves, adds, body) ->
        val pin = body.getValue("pin")
        when {
            moves -> pins.moved(pin, body["before"])
            !adds -> pins - pin
            pin in pins -> pins
            else -> pins + pin
        }
    }
}

/** As the server moves it: one that is gone stays away, and goes to the end when the one [before] which it was to be is. */
private fun List<JsonElement>.moved(
    pin: JsonElement,
    before: JsonElement?,
): List<JsonElement> {
    if (pin !in this || pin == before) return this
    val others = this - pin
    val at = others.indexOf(before).takeIf { it >= 0 } ?: others.size
    return others.take(at) + pin + others.drop(at)
}

/** What is pinned, also what this phone shows nothing of; null when the server knows no pins. */
internal fun readPins(connection: SQLiteConnection): List<Pin>? = readAll(connection)?.mapNotNull(Pin::of)

/** What is pinned as far as [scope] shows it; null when the server knows no pins. */
internal fun readPinned(
    connection: SQLiteConnection,
    scope: Scope,
): List<Pinned>? {
    val pins = readPins(connection) ?: return null
    val albums by lazy(LazyThreadSafetyMode.NONE) { readAlbums(connection).associateBy { it.id } }
    val places by lazy(LazyThreadSafetyMode.NONE) { readPlaces(connection, scope).associateBy { it.id } }
    val people by lazy(LazyThreadSafetyMode.NONE) { readPeople(connection, scope).all.associateBy { it.person.id } }
    return pins.mapNotNull { pin ->
        when (pin) {
            Pin.Favourites -> {
                Pinned.Favourites(readTimeline(connection, TimelineView.FAVOURITES, Scope.ALL, Subject.ANY).size)
            }

            Pin.Places -> {
                Pinned.Places(places.size)
            }

            is Pin.OfCollection -> {
                Pinned.OfCollection(pin.collection)
            }

            is Pin.OfAlbum -> {
                albums[pin.id]?.let(Pinned::OfAlbum)
            }

            is Pin.OfPerson -> {
                people[pin.id]?.takeUnless { it.person.isHidden }?.let(Pinned::OfPerson)
            }

            is Pin.OfPlace -> {
                places[pin.id]?.let(Pinned::OfPlace)
            }
        }
    }
}

/** Shows [change] and queues it for the server; says whether it changes anything. */
internal fun enqueue(
    connection: SQLiteConnection,
    change: PinChange,
): Boolean {
    val pins = readAll(connection) ?: return false
    val pin = change.pin.json
    val before = (change as? PinChange.Move)?.before?.json
    val changes =
        when (change) {
            is PinChange.Add -> pin !in pins
            is PinChange.Remove -> pin in pins
            is PinChange.Move -> pins.moved(pin, before) != pins
        }
    if (!changes) return false
    val body =
        buildJsonObject {
            put("pin", pin)
            before?.let { put("before", it) }
        }
    val field = if (change is PinChange.Move) Field.PIN_MOVE else Field.PIN
    insert(connection, field, change !is PinChange.Remove, name = body.toString())
    return true
}

/** The queued change of a pin as the command `POST /api/commands` takes. */
internal fun QueuedChange.pinCommand(): JsonObject =
    buildJsonObject {
        val type =
            when {
                field == Field.PIN_MOVE -> "movePin"
                value -> "pin"
                else -> "unpin"
            }
        put("type", type)
        bodyOf(checkNotNull(name)).forEach { (name, value) -> put(name, value) }
    }

private fun bodyOf(text: String) = Json.parseToJsonElement(text).jsonObject
