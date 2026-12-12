package chat.caper.android.push

import android.Manifest
import android.app.Notification
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import androidx.compose.ui.graphics.toArgb
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import androidx.core.graphics.drawable.toBitmap
import chat.caper.android.MainActivity
import chat.caper.android.R
import chat.caper.android.caperAvatarResources
import chat.caper.android.inVoice
import chat.caper.android.ui.Terracotta
import chat.caper.android.voice.VoiceCallService
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.SharedFlow

/**
 * DM calls ringing you ([IncomingCall]). The live `notification.created` event and the FCM push
 * carry the same call; whichever arrives first rings it once. With the app open it rings in the
 * app ([ringing]); otherwise as a high-priority notification with Decline and Accept that keeps
 * playing the phone's ringtone. Neither rings for a call you are already in.
 */
internal object IncomingCalls {
    const val EXTRA_ACCEPT_CALL = "chat.caper.android.acceptCall"
    private const val ACTION_DECLINE = "chat.caper.android.action.DECLINE_CALL"
    private const val NOTIFICATION_ID = 2

    /** The app is in the foreground: calls ring in it, not as notifications. */
    @Volatile var foreground = false

    private val rung = LinkedHashMap<String, Long>()
    private val mutableRinging = MutableSharedFlow<IncomingCall>(extraBufferCapacity = 4, onBufferOverflow = BufferOverflow.DROP_OLDEST)
    /** Calls a push rang while the app is open; the app shows them like live ones. */
    val ringing: SharedFlow<IncomingCall> = mutableRinging

    /** True the first time [call] is seen (by its notification ID) within its ring time. */
    @Synchronized fun claim(call: IncomingCall, now: Long = System.currentTimeMillis()): Boolean {
        rung.entries.removeAll { it.value <= now }
        if (call.notificationId in rung) return false
        rung[call.notificationId] = call.expiresAt
        return true
    }

    /** You are in (or joining) [conversationId]'s call already. */
    fun inCall(conversationId: String): Boolean = VoiceCallService.state.value.let { inVoice(it) && it.channelId == conversationId }

    private fun tag(conversationId: String) = "call:$conversationId"

    /** A push's call: rung in the open app, or as a notification while it is in the background. */
    fun ring(context: Context, call: IncomingCall) {
        if (!claim(call) || inCall(call.conversationId)) return
        if (foreground) { mutableRinging.tryEmit(call); return }
        notify(context, call)
    }

    private fun notify(context: Context, call: IncomingCall) {
        if (Build.VERSION.SDK_INT >= 33 && ContextCompat.checkSelfPermission(context, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) return
        val remaining = call.expiresAt - System.currentTimeMillis()
        if (remaining <= 0) return
        CaperNotifications.createChannels(context)
        val id = call.conversationId
        // Distinct data URIs keep the open, accept and decline PendingIntents apart, per DM.
        val open = Intent(context, MainActivity::class.java).setData(Uri.fromParts("caper-call", id, null))
            .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
            .putExtra(CaperNotifications.EXTRA_CONVERSATION_ID, id).putExtra(CaperNotifications.EXTRA_KIND, "voice.started")
        val accept = Intent(open).setData(Uri.fromParts("caper-call-accept", id, null)).putExtra(EXTRA_ACCEPT_CALL, true)
        val decline = Intent(context, IncomingCallReceiver::class.java).setAction(ACTION_DECLINE).setData(Uri.fromParts("caper-call", id, null))
        val flags = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        val avatar = call.senderAvatarId?.let { index -> ContextCompat.getDrawable(context, caperAvatarResources[index])?.toBitmap(128, 128) }
        val notification = NotificationCompat.Builder(context, CALLS_CHANNEL)
            .setSmallIcon(R.drawable.ic_caper_notification).setColor(Terracotta.toArgb())
            .setLargeIcon(avatar)
            .setContentTitle(call.title).setContentText(call.body)
            .setCategory(NotificationCompat.CATEGORY_CALL).setPriority(NotificationCompat.PRIORITY_HIGH)
            .setContentIntent(PendingIntent.getActivity(context, 0, open, flags)).setAutoCancel(true)
            .setTimeoutAfter(remaining)
            .addAction(R.drawable.lucide_phone_off, "Decline", PendingIntent.getBroadcast(context, 0, decline, flags))
            .addAction(R.drawable.lucide_phone, "Accept", PendingIntent.getActivity(context, 0, accept, flags))
            .build()
            // The ringtone repeats until it is answered, declined or swiped away, or the ring ends.
            .apply { this.flags = this.flags or Notification.FLAG_INSISTENT }
        context.getSystemService(NotificationManager::class.java).notify(tag(id), NOTIFICATION_ID, notification)
    }

    /** Takes [conversationId]'s incoming call notification away (answered, declined, or joined). */
    fun cancel(context: Context, conversationId: String) {
        context.getSystemService(NotificationManager::class.java).cancel(tag(conversationId), NOTIFICATION_ID)
    }
}

/** Decline on an incoming call notification: only the notification goes; the call carries on without you. */
class IncomingCallReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        intent.data?.schemeSpecificPart?.let { IncomingCalls.cancel(context, it) }
    }
}
