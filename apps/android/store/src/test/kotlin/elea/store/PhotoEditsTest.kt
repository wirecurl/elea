package elea.store

import elea.core.Area
import elea.core.BrushStroke
import elea.core.Gradient
import elea.core.Mask
import elea.core.Perspective
import elea.core.PhotoEdit
import elea.core.Place
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonArray
import kotlinx.serialization.json.jsonObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

/** Light and colour of the file. */
private const val PLAIN = "{}"

/** Beside other settings, that there are none. */
private const val NO_MASKS = ""","masks":[]"""

/** The edits of photos, as the queue shows them and against what the server says meanwhile. */
class PhotoEditsTest {
    @get:Rule
    val folder = TemporaryFolder()

    private lateinit var database: Database
    private lateinit var mirror: Mirror
    private lateinit var changes: Changes

    private val half = PhotoEdit(crop = Area(0.0, 0.0, 0.5, 1.0))
    private val halfSettings = settings(crop = """{"left":0.0,"top":0.0,"width":0.5,"height":1.0}""")

    /** What the app sends says that there is no perspective, and no mask. */
    private fun sentSettings(
        crop: String = """{"left":0.0,"top":0.0,"width":1.0,"height":1.0}""",
        more: String = "",
    ) = settings(crop = crop, more = ""","perspective":{}$more,"masks":[]""")

    private val sentHalf = sentSettings(crop = """{"left":0.0,"top":0.0,"width":0.5,"height":1.0}""")
    private val light = ""","adjustments":{"exposure":0.5,"sparkle":{"amount":3}}"""
    private val imported = ""","adjustments":{"look":{"name":"Fjord","lut":"${"ab".repeat(32)}","strength":50.0}}"""
    private val unknown = settings(crop = """{"left":0.0,"top":0.0,"width":0.5,"height":1.0}""", more = ""","glow":2""")

    @Before
    fun open() {
        database = Database(folder.root.resolve("library.sqlite"))
        mirror = Mirror(database)
        changes = Changes(database)
        sync(page(libraries = listOf(library()), assets = listOf(photo(1), photo(2), asset(3, kind = "video"))))
    }

    @After
    fun close() = database.close()

    /** A photo of 400 x 300 pixels, or [size] with its [edit]. */
    private fun photo(
        number: Int,
        size: Pair<Int, Int> = 400 to 300,
        edit: String? = null,
        trashedAt: String? = null,
    ) = asset(
        number,
        size = size,
        edit = edit,
        trashedAt = trashedAt,
        live = edit == null,
        resources =
            listOfNotNull(
                resource(number + 0x1000, pixels = 400 to 300),
                edit?.let { resource(0x900, "fullSizePhoto", pixels = size) },
            ),
    )

    private fun sync(
        page: String,
        number: Long = changes.beginSync(),
    ) = mirror.apply(parsed(page), number)

    private fun key(number: Int) =
        database.look { it.query("SELECT key FROM assets WHERE id = ?", id(number)) { row -> row.getLong(0) } }.single()

    private fun keys(vararg numbers: Int) = numbers.map(::key).toLongArray()

    private fun asset(number: Int): Asset = checkNotNull(database.look { readAsset(it, key(number)) })

    /** What the editor asks for when only the crop changes. */
    private fun set(
        edit: PhotoEdit,
        number: Int = 1,
    ) = asset(number).edit.let { EditChange.Set(edit, it?.colour ?: PLAIN, it?.masks.orEmpty()) }

    private fun sizeOf(number: Int) = asset(number).let { it.width to it.height }

    private fun versionOf(number: Int) =
        database.scan { readTimeline(it, TimelineView.LIBRARY) }.let { it.version(it.indexOf(key(number))) }

    private fun isLive(number: Int) =
        database.scan { readTimeline(it, TimelineView.LIBRARY) }.let { it.isLive(it.indexOf(key(number))) }

    private fun next() = checkNotNull(changes.next())

    private fun command() = next().command().toString()

    private fun sent() = next().also { changes.sent(it.id) }

    /** What is drawn here: the edit, whether that is of the file, and the light and colour it gets. */
    private fun redrawn(number: Int) =
        database.look { readRedrawn(it, id(number)) }?.let { Triple(it.edit, it.isOfFile, it.light) }

    private fun leftovers() =
        database.look { store ->
            listOf("redrawn", "change_edits", "changes").sumOf {
                store.query("SELECT count(*) FROM $it") { row -> row.getLong(0) }.single()
            }
        }

    @Test
    fun `an edit shows at once and until the server has drawn it`() {
        val before = versionOf(1)
        assertTrue(isLive(1))
        val undo = changes.enqueue(set(half), keys(1))
        assertEquals(1, undo?.count)
        assertEquals(
            AssetEdit(half, isKnown = true, isAdjusted = false, PLAIN, emptyList(), EditState.PENDING),
            asset(1).edit,
        )
        assertTrue(asset(1).isRedrawn)
        assertEquals(200 to 300, sizeOf(1))
        assertNotEquals("its pictures are others", before, versionOf(1))
        assertFalse("its motion would show what was cut away", isLive(1))
        assertEquals("""{"type":"setPhotoEdit","assetId":"${id(1)}","edit":$sentHalf}""", command())

        val drawnHere = versionOf(1)
        sent()
        sync(page(assets = listOf(photo(1, edit = edit("pending", settings = halfSettings)))))
        assertEquals("the server has yet to draw it", 200 to 300, sizeOf(1))
        assertEquals("and the picture stays", drawnHere, versionOf(1))
        assertTrue(asset(1).isRedrawn)

        sync(page(assets = listOf(photo(1, 200 to 300, edit(rendering = 0x900, settings = halfSettings)))))
        assertEquals(
            AssetEdit(half, isKnown = true, isAdjusted = false, PLAIN, emptyList(), EditState.READY),
            asset(1).edit,
        )
        assertFalse(asset(1).isRedrawn)
        assertNotEquals(drawnHere, versionOf(1))
        assertEquals(0L, leftovers())
    }

    @Test
    fun `what the server sends meanwhile does not show`() {
        changes.enqueue(set(half), keys(1))
        sync(page(assets = listOf(photo(1))))
        assertEquals(200 to 300, sizeOf(1))
        assertTrue(asset(1).isRedrawn)
        changes.enqueue(Change.FAVOURITE, keys(1))
        assertEquals("nor does another change of it get in the way", 200 to 300, sizeOf(1))
    }

    @Test
    fun `an edit is taken back, also before the server heard of it`() {
        val before = asset(1) to versionOf(1)
        val undo = checkNotNull(changes.enqueue(set(half), keys(1)))
        val id = next().commandId
        changes.enqueue(undo)
        assertEquals(before, asset(1) to versionOf(1))
        sent()
        assertEquals("""{"type":"undoPhotoEdit","commandId":"$id"}""", command())
        sent()
        sync(page(assets = listOf(photo(1))))
        assertEquals(before, asset(1) to versionOf(1))
        assertEquals(0L, leftovers())
    }

    @Test
    fun `an edit taken back leaves what was done to the photo since`() {
        val undo = checkNotNull(changes.enqueue(EditChange.Turn(1), keys(1, 2)))
        changes.enqueue(set(half, 2), keys(2))
        changes.enqueue(undo)
        assertNull(asset(1).edit)
        assertEquals(half, asset(2).edit?.settings)
    }

    @Test
    fun `photos are turned on top of the edits they have, videos and the trash are not`() {
        sync(
            page(
                assets =
                    listOf(
                        photo(2, 200 to 300, edit(rendering = 0x900, settings = halfSettings)),
                        photo(4, trashedAt = "2024-06-01T00:00:00Z"),
                    ),
            ),
        )
        assertEquals(2, changes.enqueue(EditChange.Turn(1), keys(1, 2, 3, 4))?.count)
        assertEquals(300 to 400, sizeOf(1))
        assertEquals(300 to 200, sizeOf(2))
        assertEquals(half.turnedBy(1), asset(2).edit?.settings)
        assertEquals(
            """{"type":"turnPhotos","assetIds":["${id(1)}","${id(2)}"],"quarterTurns":1}""",
            command(),
        )
        assertNull(changes.enqueue(EditChange.Turn(1), keys(3)))
    }

    @Test
    fun `turned once around, a photo is as it was`() {
        changes.enqueue(EditChange.Turn(3), keys(1))
        changes.enqueue(EditChange.Turn(1), keys(1))
        assertNull(asset(1).edit)
        assertFalse(asset(1).isRedrawn)
        assertEquals(2, changes.waiting())
    }

    @Test
    fun `settings the app does not know stay when a photo is turned and are never overwritten`() {
        sync(page(assets = listOf(photo(1, 200 to 300, edit(rendering = 0x900, settings = unknown)))))
        assertEquals(
            AssetEdit(half, isKnown = false, isAdjusted = false, PLAIN, emptyList(), EditState.READY),
            asset(1).edit,
        )
        val refusal = assertThrows(Impossible::class.java) { changes.enqueue(set(half), keys(1)) }
        assertEquals("unknown_edit", refusal.code)
        assertEquals(0, changes.waiting())

        changes.enqueue(EditChange.Turn(1), keys(1))
        assertEquals(half.turnedBy(1) to false, asset(1).edit?.let { it.settings to it.isKnown })
        assertEquals("the server's picture is turned", 300 to 200, sizeOf(1))
        assertTrue(asset(1).isRedrawn)

        changes.enqueue(EditChange.Reset, keys(1))
        assertNull("the original is always there", asset(1).edit)
        assertEquals(400 to 300, sizeOf(1))
    }

    @Test
    fun `light and colour stay when a photo is cropped, also what of them the app does not know`() {
        val lit = settings(quarterTurns = 1, more = light)
        sync(page(assets = listOf(photo(1, 300 to 400, edit(rendering = 0x900, settings = lit)))))
        val before = asset(1)
        assertEquals(
            AssetEdit(
                PhotoEdit(quarterTurns = 1),
                isKnown = true,
                isAdjusted = true,
                "{${light.drop(1)}}",
                emptyList(),
                EditState.READY,
            ),
            before.edit,
        )
        val undo = checkNotNull(changes.enqueue(set(half), keys(1)))
        assertEquals(200 to 300, sizeOf(1))
        assertEquals(half to true, asset(1).edit?.let { it.settings to it.isAdjusted })
        val cropped = sentSettings(crop = """{"left":0.0,"top":0.0,"width":0.5,"height":1.0}""", more = light)
        assertEquals(
            json("""{"type":"setPhotoEdit","assetId":"${id(1)}","edit":$cropped}"""),
            json(command()),
        )
        assertEquals(
            "cut from the picture that has them",
            Triple(half.copy(quarterTurns = 3), false, null),
            redrawn(1),
        )
        assertFalse(asset(1).lacksLight)

        changes.enqueue(undo)
        assertEquals(before.copy(edit = before.edit?.copy(state = EditState.PENDING)), asset(1))
    }

    @Test
    fun `the style beside light and colour goes back with them`() {
        val style = """{"adjustments":{"contrast":20},"fitted":{"exposure":1.0},"strength":50.0,"sparkle":1}"""
        val lit = settings(quarterTurns = 1, more = light)
        sync(page(assets = listOf(photo(1, 300 to 400, edit(rendering = 0x900, settings = lit, style = style)))))
        val before = asset(1)
        assertTrue(before.edit?.isKnown == true)
        assertNull("it shows already", changes.enqueue(set(PhotoEdit(quarterTurns = 1)), keys(1)))
        val undo = checkNotNull(changes.enqueue(set(half), keys(1)))
        val cropped = sentSettings(crop = """{"left":0.0,"top":0.0,"width":0.5,"height":1.0}""", more = light)
        assertEquals(
            json("""{"type":"setPhotoEdit","assetId":"${id(1)}","edit":$cropped,"style":$style}"""),
            json(command()),
        )
        changes.enqueue(undo)
        assertEquals(before.copy(edit = before.edit?.copy(state = EditState.PENDING)), asset(1))
    }

    @Test
    fun `light and colour set here show at once and are sent with their style`() {
        val style = """{"adjustments":{"contrast":20.0},"strength":50.0}"""
        val colour = """{"adjustments":{"contrast":10.0},"style":$style}"""
        val undo = checkNotNull(changes.enqueue(EditChange.Set(PhotoEdit.NONE, colour), keys(1)))
        assertEquals(colour to true, asset(1).edit?.let { it.colour to it.isAdjusted })
        assertEquals(Triple(PhotoEdit.NONE, true, """{"contrast":10.0}"""), redrawn(1))
        val sent = sentSettings(more = ""","adjustments":{"contrast":10.0}""")
        assertEquals(
            json("""{"type":"setPhotoEdit","assetId":"${id(1)}","edit":$sent,"style":$style}"""),
            json(command()),
        )
        assertNull("it shows already", changes.enqueue(EditChange.Set(PhotoEdit.NONE, colour), keys(1)))

        changes.enqueue(EditChange.Set(half, PLAIN), keys(1))
        assertEquals("nothing of them is left", PLAIN to false, asset(1).edit?.let { it.colour to it.isAdjusted })
        changes.enqueue(undo)
        assertEquals("something else was done since", half, asset(1).edit?.settings)

        changes.enqueue(EditChange.Set(PhotoEdit.NONE, PLAIN), keys(1))
        assertNull(asset(1).edit)
    }

    @Test
    fun `a style that does nothing any more is no edit`() {
        val style = """{"adjustments":{"contrast":20},"strength":0.0}"""
        sync(page(assets = listOf(photo(1, 300 to 400, edit(rendering = 0x900, style = style)))))
        changes.enqueue(EditChange.Turn(3), keys(1))
        assertNull(asset(1).edit)
        assertEquals(400 to 300, sizeOf(1))
    }

    @Test
    fun `without its crop a photo gets its light and colour anew`() {
        val lit = settings(crop = """{"left":0.0,"top":0.0,"width":0.5,"height":1.0}""", more = light)
        sync(page(assets = listOf(photo(1, 200 to 300, edit(rendering = 0x900, settings = lit)))))
        changes.enqueue(set(PhotoEdit.NONE), keys(1))
        assertEquals(PhotoEdit.NONE to true, asset(1).edit?.let { it.settings to it.isAdjusted })
        assertEquals("""{"type":"setPhotoEdit"""", command().take(22))
        assertEquals(400 to 300, sizeOf(1))
        assertEquals(
            "the server's picture shows too little of it",
            Triple(PhotoEdit.NONE, true, """{"exposure":0.5,"sparkle":{"amount":3}}"""),
            redrawn(1),
        )
        assertFalse(asset(1).lacksLight)

        changes.enqueue(EditChange.Reset, keys(1))
        assertNull(asset(1).edit)
        assertEquals("nor is there any now", Triple(PhotoEdit.NONE, true, null), redrawn(1))
    }

    @Test
    fun `light and colour from elsewhere show at once`() {
        sync(page(assets = listOf(photo(1, 200 to 300, edit(rendering = 0x900, settings = halfSettings)))))
        val before = versionOf(1)
        val lit = settings(crop = """{"left":0.0,"top":0.0,"width":0.5,"height":1.0}""", more = light)
        sync(page(assets = listOf(photo(1, 200 to 300, edit("pending", rendering = 0x900, settings = lit)))))
        assertEquals(Triple(half, true, """{"exposure":0.5,"sparkle":{"amount":3}}"""), redrawn(1))
        assertEquals(200 to 300, sizeOf(1))
        val plain = versionOf(1)
        assertNotEquals("it is another picture", before, plain)

        val brighter = lit.replace("0.5,\"sparkle\"", "0.75,\"sparkle\"")
        sync(page(assets = listOf(photo(1, 200 to 300, edit("pending", rendering = 0x900, settings = brighter)))))
        assertNotEquals("and again with other light", plain, versionOf(1))

        sync(page(assets = listOf(photo(1, 200 to 300, edit("failed", rendering = 0x900, settings = lit)))))
        assertNull("the photo keeps what it shows", redrawn(1))
        assertEquals(before, versionOf(1))
    }

    @Test
    fun `a photo without a picture of the server gets its light and colour here`() {
        val lit = settings(quarterTurns = 1, more = light)
        sync(page(assets = listOf(photo(1, edit = edit("pending", settings = lit)))))
        assertEquals(PhotoEdit(quarterTurns = 1) to true, redrawn(1)?.let { it.first to (it.third != null) })
        assertEquals(300 to 400, sizeOf(1))
    }

    @Test
    fun `an imported look waits for the server, whose picture stays`() {
        sync(page(assets = listOf(photo(1, 200 to 300, edit(rendering = 0x900, settings = halfSettings)))))
        val before = versionOf(1)
        val looks = settings(crop = """{"left":0.0,"top":0.0,"width":0.5,"height":1.0}""", more = imported)
        sync(page(assets = listOf(photo(1, 200 to 300, edit("pending", rendering = 0x900, settings = looks)))))
        assertEquals(false to EditState.PENDING, asset(1).let { it.isRedrawn to it.edit?.state })
        assertEquals(before, versionOf(1))
        changes.enqueue(EditChange.Turn(1), keys(1))
        assertEquals("and is turned", 300 to 200, sizeOf(1))
        assertFalse(asset(1).lacksLight)
        assertEquals("""{"type":"turnPhotos"""", command().take(20))

        changes.enqueue(set(PhotoEdit.NONE), keys(1))
        assertEquals("nothing shows more of it but the file", Triple(PhotoEdit.NONE, true, null), redrawn(1))
        assertTrue(asset(1).lacksLight)
    }

    @Test
    fun `an imported look shows at once where the phone has its table`() {
        val sha256 = "ab".repeat(32)
        val looks = settings(more = imported)
        sync(page(assets = listOf(photo(1, edit = edit("pending", settings = looks)))))
        assertFalse("it has not", asset(1).isRedrawn)

        database.write { keepTable(it, sha256, "swap".toByteArray()) }
        val colour = "{${imported.drop(1)}}"
        changes.enqueue(EditChange.Set(half, colour), keys(2))
        assertFalse(asset(2).lacksLight)
        val drawn = checkNotNull(database.look { readRedrawn(it, id(2)) })
        assertEquals(sha256 to true, drawn.table to drawn.isOfFile)
        assertEquals(json(colour), json("""{"adjustments":${drawn.light}}"""))

        sync(page(assets = listOf(photo(1, edit = edit("pending", settings = looks)))))
        assertEquals(true to false, asset(1).let { it.isRedrawn to it.lacksLight })
    }

    @Test
    fun `taking light and colour away shows the file at once`() {
        val lit = settings(more = light)
        sync(page(assets = listOf(photo(1, edit = edit(rendering = 0x900, settings = lit)))))
        changes.enqueue(EditChange.Reset, keys(1))
        assertEquals(Triple(PhotoEdit.NONE, true, null), redrawn(1))
    }

    @Test
    fun `an edit nobody here can draw waits for the server`() {
        sync(page(assets = listOf(photo(1, edit = edit("pending", settings = unknown)))))
        assertEquals(
            AssetEdit(half, isKnown = false, isAdjusted = false, PLAIN, emptyList(), EditState.PENDING),
            asset(1).edit,
        )
        assertFalse(asset(1).isRedrawn)
        assertEquals(400 to 300, sizeOf(1))
    }

    @Test
    fun `settings in no form the app can read are unknown ones`() {
        val strange = """{"quarterTurns":"one","crop":7}"""
        sync(page(assets = listOf(photo(1, 200 to 300, edit(rendering = 0x900, settings = strange)))))
        assertEquals(false, asset(1).edit?.isKnown)
        changes.enqueue(EditChange.Turn(1), keys(1))
        assertEquals(300 to 200, sizeOf(1))
    }

    @Test
    fun `an edit of an edited photo is of the size of its file`() {
        sync(page(assets = listOf(photo(1, 200 to 300, edit(rendering = 0x900, settings = halfSettings)))))
        val quarter = PhotoEdit(quarterTurns = 1, crop = Area(0.5, 0.0, 0.5, 0.25))
        changes.enqueue(set(quarter), keys(1))
        assertEquals(150 to 100, sizeOf(1))
        assertEquals("the file, not the picture of the edit", id(0x1001), asset(1).file.id)
        changes.enqueue(EditChange.Reset, keys(1))
        assertEquals(400 to 300, sizeOf(1))
        assertTrue("the server still shows the edit", asset(1).isRedrawn)
        assertEquals("""{"type":"setPhotoEdit"""", command().take(22))
        sent()
        assertEquals("""{"type":"resetPhotoEdit","assetIds":["${id(1)}"]}""", command())
    }

    @Test
    fun `saving what is there already changes nothing unless the server failed to draw it`() {
        assertNull(changes.enqueue(set(PhotoEdit.NONE), keys(1)))
        assertNull(changes.enqueue(EditChange.Reset, keys(1)))
        sync(page(assets = listOf(photo(1, edit = edit("failed", settings = halfSettings)))))
        assertEquals(EditState.FAILED, asset(1).edit?.state)
        assertFalse("the photo keeps what it shows", asset(1).isRedrawn)
        assertEquals(400 to 300, sizeOf(1))
        assertNotNull(changes.enqueue(set(half), keys(1)))
        assertEquals(EditState.PENDING, asset(1).edit?.state)
        assertTrue(asset(1).isRedrawn)
        assertNull("once is enough", changes.enqueue(set(half), keys(1)))
    }

    @Test
    fun `an edit goes to the others when one is gone, and is undone for them`() {
        val before = asset(1) to asset(2)
        val undo = checkNotNull(changes.enqueue(EditChange.Turn(1), keys(1, 2)))
        val turn = next()

        assertEquals(LeftOut(null, 1), changes.refused(turn, "asset_trashed", listOf(id(1)))?.leftOut)

        assertEquals(before.first, asset(1))
        assertEquals(1, asset(2).edit?.settings?.quarterTurns)
        assertEquals(turn.commandId to listOf(id(2)), next().let { it.commandId to it.assetIds })
        changes.enqueue(undo)
        assertEquals(before, asset(1) to asset(2))
        sent()
        sent()
        sync(page())
        assertEquals(0L, leftovers())
    }

    @Test
    fun `a refused edit is taken back with what would undo it`() {
        val before = asset(1)
        val undo = checkNotNull(changes.enqueue(set(half), keys(1)))
        val refused = next()
        assertEquals("invalid_edit", changes.refused(refused, "invalid_edit")?.code)
        assertEquals(before, asset(1))

        val again = checkNotNull(changes.enqueue(set(half), keys(1)))
        changes.enqueue(again)
        assertNull("they have taken it back themselves", changes.refused(next(), "invalid_edit"))
        assertEquals(before, asset(1))
        assertEquals(0L, leftovers())
        changes.enqueue(undo)
        assertEquals("photo_edit_not_found", changes.refused(next(), "photo_edit_not_found")?.code)
    }

    private fun stepsOf(command: String) =
        Json
            .parseToJsonElement(command)
            .jsonObject["steps"]
            ?.jsonArray
            ?.map { it.toString() }

    @Test
    fun `an edit tells the steps that led to it, the last of them as it is sent itself`() {
        val turned = """{"edit":${settings(quarterTurns = 1)},"style":null,"name":null}"""
        val crop = """{"left":0.0,"top":0.0,"width":0.499,"height":1.0}"""
        val rounded = """{"edit":${settings(crop = crop)},"name":"Warm"}"""
        changes.enqueue(set(half).copy(steps = "[$turned,$rounded]"), keys(1))
        val steps = checkNotNull(stepsOf(command()))
        assertEquals(listOf(turned, """{"edit":$sentHalf,"name":"Warm"}"""), steps)
        sent()

        changes.enqueue(set(half, 2), keys(2))
        assertNull("nothing to tell", stepsOf(command()))
    }

    @Test
    fun `an edit back to the file tells its steps, too`() {
        sync(page(assets = listOf(photo(1, 200 to 300, edit(rendering = 0x900, settings = halfSettings)))))
        val none = """{"edit":${settings()},"style":null,"name":null}"""
        changes.enqueue(EditChange.Set(PhotoEdit.NONE, PLAIN, steps = "[$none]"), keys(1))
        assertNull(asset(1).edit)
        val file = """"edit":${sentSettings()}"""
        assertEquals("""{"type":"setPhotoEdit","assetId":"${id(1)}",$file,"steps":[{$file,"name":null}]}""", command())
    }

    @Test
    fun `an edit refused with its steps goes again without them`() {
        val none = """{"edit":${settings()}}"""
        changes.enqueue(set(half).copy(steps = "[$none,$none]"), keys(1))
        val first = next()
        assertNull(changes.refused(first, "invalid_request"))
        assertEquals("it still shows", half, asset(1).edit?.settings)
        val again = next()
        assertEquals(first.commandId, again.commandId)
        assertNull(stepsOf(again.command().toString()))
        assertEquals("invalid_request", changes.refused(again, "invalid_request")?.code)
        assertNull(asset(1).edit)
        assertEquals(0L, leftovers())
    }

    @Test
    fun `an edit of a photo that was changed elsewhere is given up as one, with its steps`() {
        changes.enqueue(set(half).copy(steps = """[{"edit":${settings()}},{"edit":${settings()}}]"""), keys(1))
        assertEquals(RefusedChange("picture_changed", isEdit = true), changes.refused(next(), "picture_changed"))
        assertNull(asset(1).edit)
        assertEquals(0L, leftovers())
    }

    /** Settings with this [perspective], in the JSON of the server. */
    private fun tilted(
        perspective: String,
        quarterTurns: Int = 0,
        more: String = "",
    ) = settings(quarterTurns, more = ""","perspective":$perspective$more""")

    /** The command that gives the first photo this [edit]. */
    private fun setting(edit: String) = """{"type":"setPhotoEdit","assetId":"${id(1)}","edit":$edit}"""

    private fun sync(
        number: Int,
        settings: String,
    ) = sync(page(assets = listOf(photo(number, edit = edit("pending", settings = settings)))))

    @Test
    fun `a perspective is an edit, which is sent whole and also when it is none any more`() {
        sync(1, tilted("""{"vertical":30.0}"""))
        assertEquals(
            PhotoEdit(perspective = Perspective(30.0)) to true,
            asset(1).edit?.let { it.settings to it.isKnown },
        )
        changes.enqueue(set(PhotoEdit(perspective = Perspective(horizontal = -12.0))), keys(1))
        val across = tilted("""{"horizontal":-12.0}""", more = NO_MASKS)
        assertEquals(json(setting(across)), json(command()))
        sent()
        changes.enqueue(set(PhotoEdit(quarterTurns = 1)), keys(1))
        val none = tilted("{}", quarterTurns = 1, more = NO_MASKS)
        assertEquals(json(setting(none)), json(command()))
    }

    @Test
    fun `a perspective is told to every server, as one that knows none has to refuse the edit`() {
        val command = json("""{"type":"setPhotoEdit","edit":${tilted("""{"vertical":30.0}""")},"steps":[]}""")
        assertEquals(command, command.jsonObject.knownTo(0))
    }

    @Test
    fun `what a later app made of a perspective is not known here, and stays`() {
        sync(1, tilted("""{"vertical":30.0,"roll":4}"""))
        val refusal = assertThrows(Impossible::class.java) { changes.enqueue(set(half), keys(1)) }
        assertEquals("unknown_edit", refusal.code)
        changes.enqueue(EditChange.Turn(1), keys(1))
        val turned = PhotoEdit(quarterTurns = 1, perspective = Perspective(30.0))
        assertEquals(turned to false, asset(1).edit?.let { it.settings to it.isKnown })
    }

    /** A sky that is darker, as the server has it, and a stroke of a brush that does nothing yet. */
    private val darkSky = """{"gradient":{"from":[0.5,0.1],"to":[0.5,0.4]},"adjustments":{"exposure":-1.0}}"""
    private val masks =
        listOf(
            Mask(Gradient(Place(0.5, 0.1), Place(0.5, 0.4)), adjustments = mapOf("exposure" to -1.0)),
            Mask(strokes = listOf(BrushStroke(0.05, 50.0, points = listOf(Place(0.2, 0.3))))),
        )
    private val stroke = """{"strokes":[{"radius":0.05,"softness":50.0,"points":[[0.2,0.3]]}]}"""

    private fun masked(vararg masks: String) = ""","masks":[${masks.joinToString(",")}]"""

    private fun masksOf(number: Int) = asset(number).edit?.masks

    @Test
    fun `masks show at once and are sent whole, also when there are none any more`() {
        val undo = changes.enqueue(EditChange.Set(PhotoEdit.NONE, PLAIN, masks), keys(1))
        val edit = checkNotNull(asset(1).edit)
        assertEquals(Triple(masks, true, false), Triple(edit.masks, edit.isKnown, edit.isAdjusted))
        assertTrue(asset(1).isRedrawn)
        assertEquals(Triple(PhotoEdit.NONE, true, "{}"), redrawn(1))
        assertEquals(masks, database.look { readRedrawn(it, id(1)) }?.masks)
        assertEquals(json(setting(tilted("{}", more = masked(darkSky, stroke)))), json(command()))

        changes.enqueue(checkNotNull(undo))
        assertNull(asset(1).edit)
        changes.enqueue(EditChange.Set(half, PLAIN, masks), keys(1))
        changes.enqueue(EditChange.Set(half, PLAIN), keys(1))
        assertEquals(emptyList<Mask>(), masksOf(1))
    }

    @Test
    fun `masks the server has drawn show as its picture does, however it writes them`() {
        val short = """{"adjustments":{"exposure":-1},"gradient":{"to":[0.5,0.4],"from":[0.5,0.1]}}"""
        val lit = settings(more = masked(short))
        sync(page(assets = listOf(photo(1, edit = edit(rendering = 0x900, settings = lit)))))
        assertFalse(asset(1).isRedrawn)
        assertNull("it shows already", changes.enqueue(EditChange.Set(PhotoEdit.NONE, PLAIN, masks.take(1)), keys(1)))
        changes.enqueue(set(half), keys(1))
        assertEquals("cut from the picture that has them", Triple(half, false, null), redrawn(1))
        changes.enqueue(EditChange.Set(half, PLAIN, masks), keys(1))
        assertEquals("one more", Triple(half, true, "{}"), redrawn(1))
    }

    @Test
    fun `masks stay when a photo is turned, gets a look or the light and colour of another`() {
        val lit = settings(more = masked(darkSky))
        sync(page(assets = listOf(1, 2).map { photo(it, edit = edit(rendering = 0x900 + it, settings = lit)) }))
        val mask = masks.take(1)
        changes.enqueue(EditChange.Turn(1), keys(1))
        assertEquals(mask, masksOf(1))
        assertEquals(1, undoOf(restyle(1))?.count)
        assertEquals(mask to laid(1, 1), asset(1).edit?.let { it.masks to it.colour })
        assertEquals(1, paste(2)?.count)
        assertEquals(mask to copied, asset(2).edit?.let { it.masks to it.colour })
        changes.enqueue(EditChange.Paste(PLAIN), keys(2))
        assertEquals("nothing copied takes none away", mask to PLAIN, asset(2).edit?.let { it.masks to it.colour })
        changes.enqueue(EditChange.Reset, keys(2))
        assertNull(asset(2).edit)
    }

    @Test
    fun `masks are not copied with light and colour`() {
        val lit = settings(more = light + masked(darkSky))
        sync(1, lit)
        sync(2, settings(more = masked(darkSky)))
        assertEquals("{${light.drop(1)}}", database.look { readColour(it, keys(1)) })
        assertNull("it has none of its own", database.look { readColour(it, keys(2)) })
    }

    @Test
    fun `what a later app made of masks is not known here, and stays`() {
        val later = """{"subject":true,"adjustments":{"exposure":-1.0}}"""
        sync(1, settings(more = masked(darkSky, later)))
        val refusal = assertThrows(Impossible::class.java) { changes.enqueue(set(half), keys(1)) }
        assertEquals("unknown_edit", refusal.code)
        assertNull("it is for the server to draw", redrawn(1))
        changes.enqueue(EditChange.Turn(1), keys(1))
        assertEquals(false to emptyList<Mask>(), asset(1).edit?.let { it.isKnown to it.masks })
        assertTrue(database.look { readEdit(it, id(1)) }?.settings == PhotoEdit(quarterTurns = 1))
        assertNull("one with a mask not known gets no look", database.look { readUnstyled(it, key(1)) })
    }

    @Test
    fun `an edit that takes the last mask away says so, also without its steps`() {
        sync(1, settings(more = masked(darkSky)))
        val step = """{"edit":${settings()}}"""
        changes.enqueue(EditChange.Set(PhotoEdit.NONE, PLAIN, steps = "[$step,$step]"), keys(1))
        assertNull(asset(1).edit)
        assertNull(changes.refused(next(), "invalid_request"))
        assertEquals(json(setting(sentSettings())), json(command()))
        assertNull(asset(1).edit)
    }

    @Test
    fun `an edit that an earlier app queued does not say that there are no masks`() {
        val step = """{"edit":${settings()}}"""
        changes.enqueue(set(half).copy(steps = "[$step,$step]"), keys(1))
        // It queued no settings where nothing is left of an edit.
        database.write { it.run("UPDATE change_edits SET settings = NULL") }
        assertEquals(json(tilted("{}")), json(command()).jsonObject["edit"])
    }

    @Test
    fun `masks are told to every server, as one that knows none has to refuse the edit`() {
        val some = json("""{"type":"setPhotoEdit","edit":${settings(more = masked(darkSky))},"steps":[]}""")
        assertEquals(some, some.jsonObject.knownTo(0))
        val none = json("""{"type":"setPhotoEdit","edit":${sentSettings()}}""").jsonObject
        assertEquals(none, none.knownTo(4))
        assertEquals(json(tilted("{}")), none.knownTo(3)["edit"])
        assertEquals(json(settings()), none.knownTo(2)["edit"])
    }

    /** A look as it was chosen on another photo. */
    private fun look(more: String = "") = """{"adjustments":{"contrast":20.0},"name":"Warm","strength":50.0$more}"""

    /** [look] on a photo, on which it became this much [contrast]. */
    private fun laid(
        number: Int,
        contrast: Int,
    ) = """{"adjustments":{"contrast":$contrast.0},"style":${look(""","fitted":{"contrast":$number.0}""")}}"""

    private fun unstyled(number: Int) = checkNotNull(database.look { readUnstyled(it, key(number)) })

    private fun restyle(vararg numbers: Int) =
        changes.restyle(numbers.map { Restyled(unstyled(it), laid(it, contrast = it)) }, look())

    private fun undoOf(restyling: Restyling) = (restyling as Restyling.Done).undo

    /** What asks the server to lay [look] on these. */
    private fun adjust(numbers: Iterable<Int>) =
        json(
            """
            {"type":"adjustPhotos","assetIds":[${numbers.joinToString { "\"${id(it)}\"" }}],
             "adjustments":{"contrast":20.0},"strength":50.0,"name":"Warm","mode":"style"}
            """,
        )

    @Test
    fun `a look is laid on many photos at once, each fitted, and goes to the server in parts`() {
        val lit = settings(crop = """{"left":0.0,"top":0.0,"width":0.5,"height":1.0}""", more = light)
        val many = (10..<260).toList()
        sync(
            page(
                assets =
                    many.map { photo(it) } + photo(1, 200 to 300, edit(rendering = 0x900, settings = lit)),
            ),
        )
        assertEquals(
            "{${light.drop(1)}}" to (400 to 300),
            unstyled(1).let { it.colour to it.size?.run { width to height } },
        )
        assertEquals(251, undoOf(restyle(1, *many.toIntArray()))?.count)
        assertEquals(half to laid(1, 1), asset(1).edit?.let { it.settings to it.colour })
        assertEquals("""{"contrast":17.0}""", redrawn(17)?.third)

        val all = listOf(1) + many
        for (part in all.chunked(100)) {
            assertEquals(adjust(part), json(command()))
            sent()
        }
        assertEquals(0, changes.waiting())
    }

    @Test
    fun `undoing a look takes back what the server has and what still waits`() {
        val many = (10..<260).toList()
        sync(page(assets = many.map { photo(it) }))
        val undo = checkNotNull(undoOf(restyle(*many.toIntArray())))
        val first = sent().commandId
        changes.enqueue(undo)
        assertTrue(many.all { asset(it).edit == null })
        val left = generateSequence { changes.next()?.also { changes.sent(it.id) } }.toList()
        assertEquals(
            listOf(Field.PHOTO_STYLE to true, Field.PHOTO_STYLE to true) + List(3) { Field.PHOTO_UNDO to false },
            left.map { it.field to it.value },
        )
        assertEquals(
            "the last goes first",
            listOf(left[1].commandId, left[0].commandId, first),
            left.drop(2).map { it.name },
        )
        sync(page(assets = many.map { photo(it) }))
        assertEquals(0L, leftovers())
    }

    @Test
    fun `a look is left out where the server has no thumbnail yet, and the user is told`() {
        val before = asset(1)
        val undo = checkNotNull(undoOf(restyle(1, 2)))
        val first = next()
        val told = changes.refused(first, "photos_not_ready", listOf(id(1)))
        assertEquals("photos_not_ready" to LeftOut(null, 1), told?.let { it.code to it.leftOut })
        assertEquals(before, asset(1))
        assertEquals(laid(2, 2), asset(2).edit?.colour)
        val again = next()
        assertEquals("the same command, which the server applies once", first.commandId, again.commandId)
        assertEquals(adjust(listOf(2)), again.command())

        val none = changes.refused(again, "photos_not_ready", listOf(id(2)))
        assertEquals("photos_not_ready" to null, none?.let { it.code to it.leftOut })
        assertNull(asset(2).edit)
        changes.enqueue(undo)
        assertNull(asset(2).edit)
    }

    @Test
    fun `nothing is saved of a look when a photo was edited while it was fitted`() {
        val fitted = listOf(1, 2).map { Restyled(unstyled(it), laid(it, it)) }
        changes.enqueue(EditChange.Turn(1), keys(2))
        val restyling = changes.restyle(fitted, look())
        assertEquals(listOf(key(2)), (restyling as Restyling.Overtaken).keys)
        assertNull(asset(1).edit)
        assertEquals("only the turn", 1, changes.waiting())
    }

    @Test
    fun `an edit that only came back from the server does not get in the way of a look`() {
        changes.enqueue(EditChange.Set(half, """{"adjustments":{"contrast":1.0,"tint":2.0}}"""), keys(1))
        val fitted = Restyled(unstyled(1), laid(1, 1))
        sent()
        val stored =
            """{"crop":{"height":1.0,"left":0.0,"top":0.0,"width":0.5},"quarterTurns":0,"mirrored":false,
                "straighten":0.0,"adjustments":{"tint":2.0,"contrast":1.0}}"""
        sync(page(assets = listOf(photo(1, 200 to 300, edit(rendering = 0x900, settings = stored)))))
        assertEquals(1, undoOf(changes.restyle(listOf(fitted), look()))?.count)
    }

    @Test
    fun `videos, the trash and edits of a later app get no look`() {
        sync(
            page(
                assets =
                    listOf(
                        photo(2, 200 to 300, edit(rendering = 0x900, settings = unknown)),
                        photo(4, trashedAt = "2024-06-01T00:00:00Z"),
                    ),
            ),
        )
        val stylable = database.look { stylableAmong(it, keys(1, 2, 3, 4, 1) + 4711) }
        assertEquals(Triple(listOf(key(1)), 1, 1), stylable.run { Triple(keys, videos, later) })
        for (number in 2..4) assertNull("$number", database.look { readUnstyled(it, key(number)) })
        assertNull(database.look { readUnstyled(it, 4711) })

        val fitted = Restyled(unstyled(1), laid(1, 1))
        sync(page(assets = listOf(photo(1, trashedAt = "2024-06-01T00:00:00Z"))))
        assertNull("it is in the trash by now", undoOf(changes.restyle(listOf(fitted), look())))
        assertEquals(0, changes.waiting())
    }

    @Test
    fun `a look a photo has already is not saved again, nor one that does nothing to it`() {
        restyle(1)
        assertNull(undoOf(restyle(1)))
        assertEquals(1, changes.waiting())
        sent()

        val idle = """{"adjustments":{},"style":${look()}}"""
        assertNull(undoOf(changes.restyle(listOf(Restyled(unstyled(2), idle)), look())))
        assertEquals(0, changes.waiting())
        assertEquals(
            "but it takes away what was there",
            1,
            undoOf(changes.restyle(listOf(Restyled(unstyled(1), idle)), look()))?.count,
        )
        assertNull(asset(1).edit)
    }

    @Test
    fun `a look is sent as exact as it was laid on`() {
        changes.restyle(listOf(Restyled(unstyled(1), laid(1, 1))), look(""","exact":true,"own":{},"fitted":{}"""))
        val sent = next().command()
        assertEquals("true", sent["exact"].toString())
        assertEquals(setOf("type", "assetIds", "adjustments", "strength", "exact", "name", "mode"), sent.keys)
    }

    /** Light and colour with the style in them, as they are copied from a photo. */
    private val copied = """{"adjustments":{"contrast":10.0},"style":${look(""","sparkle":1""")}}"""

    private fun paste(vararg numbers: Int) = changes.enqueue(EditChange.Paste(copied), keys(*numbers))

    @Test
    fun `light and colour of another photo replace those of many, and nothing else of them`() {
        val lit = settings(crop = """{"left":0.0,"top":0.0,"width":0.5,"height":1.0}""", more = light)
        val later = settings(quarterTurns = 1, more = ""","sparkle":{"size":3}$light""")
        sync(
            page(
                assets =
                    listOf(
                        photo(1, 200 to 300, edit(rendering = 0x900, settings = lit)),
                        photo(2, 300 to 400, edit(rendering = 0x901, settings = later)),
                        photo(4, trashedAt = "2024-06-01T00:00:00Z"),
                    ) + (10..<1210).map { photo(it) },
            ),
        )
        assertEquals("not the video and the trash", 2, paste(1, 2, 3, 4)?.count)
        assertEquals(half to copied, asset(1).edit?.let { it.settings to it.colour })
        val kept = checkNotNull(asset(2).edit)
        assertEquals(PhotoEdit(quarterTurns = 1) to copied, kept.settings to kept.colour)
        assertFalse("what a later app set stays", kept.isKnown)
        assertEquals(
            json(
                """
                {"type":"adjustPhotos","assetIds":["${id(1)}","${id(2)}"],"adjustments":{"contrast":10.0},
                 "style":${look(""","sparkle":1""")},"strength":100.0,"mode":"replace"}
                """,
            ),
            json(command()),
        )
        assertEquals("they have it already", null, paste(1, 2))
        sent()

        assertEquals(1200, paste(*(10..<1210).toList().toIntArray())?.count)
        assertEquals("nothing has to be fitted", listOf(1000, 200), List(2) { sent().assetIds.size })
    }

    @Test
    fun `pasted light and colour can be taken back, and go without the photos the server refuses`() {
        sync(page(assets = listOf(photo(2))))
        val before = asset(1)
        val undo = checkNotNull(paste(1, 2))
        val first = next()
        val told = changes.refused(first, "assets_not_found", listOf(id(2)))
        assertEquals("assets_not_found" to LeftOut(null, 1), told?.let { it.code to it.leftOut })
        assertEquals(first.commandId to listOf(id(1)), next().let { it.commandId to it.assetIds })
        assertEquals(copied, asset(1).edit?.colour)
        changes.enqueue(undo)
        assertEquals(before, asset(1))
        assertNull(asset(2).edit)
    }

    @Test
    fun `light and colour are copied from exactly one photo that has any`() {
        sync(
            page(assets = listOf(photo(2, 300 to 400, edit(rendering = 0x900, settings = settings(quarterTurns = 1))))),
        )

        fun copyOf(vararg numbers: Int) = database.look { readColour(it, keys(*numbers)) }
        paste(1)
        assertEquals("what waits for the server counts", copied, copyOf(1))
        assertEquals("next to a video", copied, copyOf(1, 3))
        assertNull("of several nobody knows which", copyOf(1, 2))
        assertNull("only turned", copyOf(2))
        assertNull("only a video", copyOf(3))
        assertNull(copyOf())
    }

    @Test
    fun `faces are where the picture drawn here has them`() {
        sync(page(faces = listOf(face(30, asset = 1, size = 0.2), face(31, asset = 1, size = 0.0))))
        val place = checkNotNull(faces(1).first { it.id == id(30) }.place)
        val version = faces(1).first { it.id == id(30) }.face.version
        changes.enqueue(EditChange.Turn(1), keys(1))
        val turned = faces(1).first { it.id == id(30) }
        assertEquals(1 - place.top - place.height, checkNotNull(turned.place).left, 1e-9)
        assertEquals(place.left, checkNotNull(turned.place).top, 1e-9)
        assertEquals("the server still cuts it out of its own picture", version, turned.face.version)
        assertNull("one cut away stays so", faces(1).first { it.id == id(31) }.place)

        changes.enqueue(set(PhotoEdit(crop = Area(0.75, 0.75, 0.25, 0.25))), keys(1))
        assertNull("nothing is left of it", faces(1).first { it.id == id(30) }.place)
    }

    @Test
    fun `faces of an edited photo go back to where its file has them`() {
        val turned = settings(quarterTurns = 1)
        sync(
            page(
                assets = listOf(photo(1, 300 to 400, edit(rendering = 0x900, settings = turned))),
                faces = listOf(face(30, asset = 1, size = 0.2)),
            ),
        )
        val shown = checkNotNull(faces(1).single().place)
        changes.enqueue(EditChange.Reset, keys(1))
        val place = checkNotNull(faces(1).single().place)
        assertEquals(shown.top, place.left, 1e-9)
        assertEquals(1 - shown.left - shown.width, place.top, 1e-9)
    }

    @Test
    fun `nobody is framed in a picture the server does not have`() {
        changes.enqueue(EditChange.Turn(1), keys(1))
        val add = FaceChange.Add(key(1), Area(0.1, 0.1, 0.2, 0.2), geometry = null, whose = null)
        assertEquals("picture_changed", assertThrows(Impossible::class.java) { changes.enqueue(add) }.code)
    }

    @Test
    fun `a photo that is gone takes its edit along`() {
        changes.enqueue(set(half), keys(1))
        sync(page(tombstones = listOf(gone("asset", id(1)))))
        sent()
        sync(page())
        assertEquals(0L, leftovers())
    }

    private fun json(text: String) = Json.parseToJsonElement(text)

    private fun faces(number: Int) = database.look { readFaces(it, key(number)) }
}
