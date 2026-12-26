package elea.store

import elea.core.ApiClient
import elea.core.ApiException
import elea.core.ServerInfo
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.withContext
import java.io.File
import java.io.IOException

/** From which [ServerEditing.level] on a server draws a perspective. */
public const val PERSPECTIVE_SINCE: Int = 3

/** From which on it draws masks. */
public const val MASKS_SINCE: Int = 4

/** What the server draws of an edit. What it last said is kept in a [file], and so there without it, too. */
public class ServerEditing internal constructor(
    private val api: ApiClient,
    private val file: File,
) {
    private val mutableLevel = MutableStateFlow(read())

    /** As [ServerInfo.editing]; 0 before the server was ever asked. */
    public val level: StateFlow<Int> = mutableLevel.asStateFlow()

    /** Asks the server. Fails with an [ApiException] when it cannot be asked. */
    public suspend fun refresh() {
        val now = api.get<ServerInfo>("api/server").editing
        if (now == mutableLevel.value) return
        mutableLevel.value = now
        withContext(Dispatchers.IO) {
            try {
                file.writeText("$now")
            } catch (_: IOException) {
                // The server says it again the next time.
            }
        }
    }

    private fun read(): Int =
        try {
            file.readText().toIntOrNull() ?: 0
        } catch (_: IOException) {
            0
        }
}
