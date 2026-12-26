package elea.android.ui.collections

import androidx.compose.material3.HorizontalDivider
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.State
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import elea.android.R
import elea.android.ui.albums.MenuItem
import elea.android.ui.components.IconSwitch
import elea.store.Library
import elea.store.Pin
import elea.store.PinChange
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/** What the user has at the top of their collections, for whatever can be pinned there. */
@Stable
internal class Pins(
    private val library: Library,
    private val scope: CoroutineScope,
    all: State<List<Pin>?>,
) {
    private val all by all

    /** Null as long as the server is not known to have pins. */
    fun has(pin: Pin): Boolean? = all?.contains(pin)

    /** Tells nothing of the outcome, as what can go wrong shows like any other change that was refused. */
    fun change(change: PinChange) {
        scope.launch { library.change(change) }
    }
}

internal val LocalPins = staticCompositionLocalOf<Pins> { error("only for who is signed in") }

@Composable
internal fun rememberPins(library: Library): Pins {
    val scope = rememberCoroutineScope()
    val all = library.pins.collectAsStateWithLifecycle(null)
    return remember(library, scope, all) { Pins(library, scope, all) }
}

private fun change(
    pin: Pin,
    pins: Boolean,
) = if (pins) PinChange.Add(pin) else PinChange.Remove(pin)

/** Pins what a page shows, or takes the pin away. */
@Composable
internal fun PinAction(pin: Pin) {
    val pins = LocalPins.current
    val isOn = pins.has(pin) ?: return
    IconSwitch(R.drawable.lucide_pin, stringResource(R.string.pin_add), isOn) { pins.change(change(pin, it)) }
}

/** The same in a menu, which [choose] closes; with a line [below] it if other items follow. */
@Composable
internal fun PinMenuItem(
    pin: Pin,
    choose: (() -> Unit) -> Unit,
    below: Boolean = false,
) {
    val pins = LocalPins.current
    val isOn = pins.has(pin) ?: return
    val (icon, label) =
        if (isOn) R.drawable.lucide_pin_off to R.string.pin_remove else R.drawable.lucide_pin to R.string.pin_add
    MenuItem(icon, label) { choose { pins.change(change(pin, !isOn)) } }
    if (below) HorizontalDivider()
}
