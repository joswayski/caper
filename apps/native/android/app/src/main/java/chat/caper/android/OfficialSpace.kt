package chat.caper.android

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Button
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import chat.caper.android.model.OfficialSpace
import chat.caper.android.ui.Border
import chat.caper.android.ui.ErrorText
import chat.caper.android.ui.PillShape
import chat.caper.android.ui.SurfaceRaised
import chat.caper.android.ui.TerracottaBorder
import chat.caper.android.ui.TerracottaBright
import chat.caper.android.ui.TerracottaDark
import chat.caper.android.ui.TerracottaLight
import chat.caper.android.ui.Text
import chat.caper.android.ui.TextMuted
import chat.caper.android.ui.neutralOutlinedButtonColors
import chat.caper.android.ui.primaryButtonColors

/** Marks the official Caper space beside its name (web's compact OfficialBadge). The server sets `official`; no owner can claim it. */
@Composable internal fun OfficialBadgeIcon(modifier: Modifier = Modifier, size: Dp = 16.dp) =
    Icon(painterResource(R.drawable.lucide_badge_check), "Official", modifier.size(size), tint = TerracottaBright)

/** The "Official" pill (web's OfficialBadge), on the invite preview and the offer. */
@Composable internal fun OfficialPill() {
    Surface(color = TerracottaDark, border = BorderStroke(1.dp, TerracottaBorder), shape = PillShape) {
        Row(Modifier.padding(start = 5.dp, end = 7.dp, top = 2.dp, bottom = 2.dp).semantics(mergeDescendants = true) {},
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(4.dp)) {
            Icon(painterResource(R.drawable.lucide_badge_check), null, Modifier.size(13.dp), tint = TerracottaBright)
            Text("Official", color = TerracottaLight, fontSize = 11.sp, fontWeight = FontWeight.Bold)
        }
    }
}

/**
 * Web's OfficialSpaceOffer: the one-time offer to join the official Caper space, after onboarding or
 * on the next launch for older accounts. Join space or Not now answers it on every device; closing
 * any other way asks again next launch.
 */
@Composable internal fun OfficialSpaceOfferDialog(offer: OfficialSpace, viewModel: CaperViewModel, close: () -> Unit) {
    val space = offer.space ?: return
    // Which answer is being sent: only that button says so.
    var pending by remember { mutableStateOf<Boolean?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    fun respond(join: Boolean) {
        if (pending != null) return
        pending = join; error = null
        viewModel.answerOfficialOffer(join) { error = it; pending = null }
    }
    CaperDialog("Welcome to Caper", close, busy = pending != null) {
        Surface(Modifier.size(56.dp).clearAndSetSemantics {}, color = SurfaceRaised, shape = MaterialTheme.shapes.medium, border = BorderStroke(1.dp, Border)) {
            SpaceTileFace(space.name, space.iconAsset, space.iconUrl, 56.dp, TextMuted, fontSize = 22.sp)
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text("Join the official ${space.name} space?", Modifier.weight(1f, fill = false).semantics { heading() }, fontSize = 20.sp, fontWeight = FontWeight.Bold)
            Spacer(Modifier.width(8.dp))
            OfficialPill()
        }
        Text("Give feedback, ask for help and see what’s new. The Caper team is there, so if anything trips you up while you’re getting set up, just ask.", color = TextMuted)
        Text(buildAnnotatedString {
            append("Anywhere in Caper, mention ")
            withStyle(SpanStyle(color = Text, fontWeight = FontWeight.Bold)) { append("@caper") }
            append(" (or @feedback) in a message to send it to the team.")
        }, color = TextMuted)
        if (offer.memberCount > 0) Text("${offer.memberCount} ${if (offer.memberCount == 1) "member" else "members"}", color = TextMuted, fontSize = 12.sp)
        error?.let { Text(it, Modifier.semantics { liveRegion = LiveRegionMode.Polite }, color = ErrorText, fontSize = 12.sp) }
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
            OutlinedButton({ respond(false) }, enabled = pending == null, shape = MaterialTheme.shapes.small, colors = neutralOutlinedButtonColors()) {
                PendingLabel("Not now", "Saving…", pending == false)
            }
            Spacer(Modifier.width(8.dp))
            Button({ respond(true) }, enabled = pending == null, shape = MaterialTheme.shapes.small, colors = primaryButtonColors()) {
                PendingLabel("Join space", "Joining…", pending == true)
            }
        }
    }
}
