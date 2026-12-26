package elea.core

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.encodeToJsonElement
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class MaskTest {
    private val gradient = """{"gradient":{"from":[0.5,0.1],"to":[0.5,0.4]}"""

    private fun known(vararg masks: String) =
        Mask.allKnown(Json.parseToJsonElement(masks.joinToString(",", prefix = "[", postfix = "]")))

    @Test
    fun `masks are read and written as the server has them`() {
        val masks =
            listOf(
                """{"gradient":{"from":[0.5,0.1],"to":[0.5,0.4]},"inverted":true,"adjustments":{"exposure":-1.0}}""",
                """{"circle":{"centre":[0.5,0.3],"radii":[0.2,0.1],"angle":30.0,"feather":50.0}}""",
                """{"strokes":[{"radius":0.1,"softness":50.0,"erases":true,"points":[[0.1,0.2],[0.3,0.4]]}],""" +
                    """"brightness":{"low":20.0,"high":100.0}}""",
            )
        val read = checkNotNull(known(*masks.toTypedArray()))
        assertEquals(MaskKind.entries, read.map { it.kind })
        assertEquals(listOf(false, true, true), read.map { it.isNeutral })
        assertEquals(
            Place(0.1, 0.2),
            read[2]
                .strokes
                .single()
                .points
                .first(),
        )
        assertEquals(masks.map(Json::parseToJsonElement), read.map { Json.encodeToJsonElement(it) })
    }

    @Test
    fun `what a later app says of masks makes them unknown`() {
        assertEquals(1, known("$gradient}")?.size)
        assertNull("a field", known("""$gradient,"subject":true}"""))
        assertNull("an amount", known("""$gradient,"adjustments":{"grain":10.0}}"""))
        assertNull("in a part of one", known("""{"circle":{"centre":[0,0],"radii":[1,1],"feather":1,"corners":2}}"""))
        assertNull("no place in a photo", known("""{"gradient":{"from":[0.5,0.1,0.2],"to":[0.5,0.4]}}"""))
        assertNull("something else", known("\"sky\""))
        assertNull(Mask.allKnown(Json.parseToJsonElement("{}")))
        assertNull("more than there can be", known(*Array(MOST_MASKS + 1) { "$gradient}" }))
        assertEquals(MOST_MASKS, known(*Array(MOST_MASKS) { "$gradient}" })?.size)
    }

    @Test
    fun `a mask is neutral while it changes nothing`() {
        val mask = Mask(Gradient(Place(0.5, 0.1), Place(0.5, 0.4)))
        assertTrue(mask.isNeutral)
        assertTrue(mask.copy(adjustments = mapOf("exposure" to 0.0)).isNeutral)
        assertFalse(mask.copy(adjustments = mapOf("exposure" to 0.5)).isNeutral)
    }
}
