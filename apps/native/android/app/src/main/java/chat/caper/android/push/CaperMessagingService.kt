package chat.caper.android.push

import android.app.NotificationManager
import android.content.Context
import chat.caper.android.BuildConfig
import chat.caper.android.data.CaperApi
import chat.caper.android.data.TokenStore
import com.google.firebase.messaging.FirebaseMessaging
import com.google.firebase.messaging.FirebaseMessagingService
import com.google.firebase.messaging.RemoteMessage
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.tasks.await
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import java.security.MessageDigest

/** What opening the app does about push for an account that hasn't turned it on on this phone. */
enum class PushOffer { NONE, ENABLE, ASK }

/**
 * Push is on by default. Opening the app turns it on when Android already allows
 * notifications, or asks once (Android 13+), unless the account turned it off here
 * or the server doesn't offer FCM.
 */
fun pushOffer(firebase: Boolean, turnedOff: Boolean, offered: Boolean, permitted: Boolean, asked: Boolean): PushOffer = when {
    !firebase || turnedOff || !offered -> PushOffer.NONE
    permitted -> PushOffer.ENABLE
    asked -> PushOffer.NONE
    else -> PushOffer.ASK
}

object PushRegistration {
    private const val PREFS = "push_preferences"
    private const val ENABLED = "enabledSession"
    /** Per account: turned push off in User settings on this phone. Logout doesn't set it. */
    private const val TURNED_OFF = "turnedOff:"
    /** Per account: already shown the Android 13+ prompt, so app open never asks again. */
    private const val ASKED = "asked:"
    private fun sessionKey(token: String) = MessageDigest.getInstance("SHA-256").digest(token.toByteArray()).joinToString("") { "%02x".format(it) }
    private fun preferences(context: Context) = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)

    fun turnedOff(context: Context, accountId: String) = preferences(context).getBoolean(TURNED_OFF + accountId, false)
    fun setTurnedOff(context: Context, accountId: String, off: Boolean) {
        preferences(context).edit().putBoolean(TURNED_OFF + accountId, off).apply()
    }
    fun asked(context: Context, accountId: String) = preferences(context).getBoolean(ASKED + accountId, false)
    fun markAsked(context: Context, accountId: String) { preferences(context).edit().putBoolean(ASKED + accountId, true).apply() }

    fun enabled(context: Context): Boolean {
        if (!BuildConfig.FIREBASE_ENABLED) return false
        val token = TokenStore(context).read() ?: return false
        return context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString(ENABLED, null) == sessionKey(token)
    }

    suspend fun isEnabled(context: Context): Boolean = withContext(Dispatchers.IO) { enabled(context) }

    suspend fun enable(context: Context) = withContext(Dispatchers.IO) {
        if (!BuildConfig.FIREBASE_ENABLED) return@withContext
        val accountToken = TokenStore(context).read() ?: return@withContext
        check(context.getSystemService(NotificationManager::class.java).areNotificationsEnabled()) { "Allow notifications in Android settings first." }
        if ("fcm" !in CaperApi().pushConfig(accountToken).platforms) return@withContext
        val messaging = FirebaseMessaging.getInstance()
        messaging.isAutoInitEnabled = true
        val deviceToken = messaging.token.await()
        if (TokenStore(context).read() != accountToken) return@withContext
        CaperNotifications.createChannels(context)
        CaperApi().registerPush(accountToken, deviceToken, BuildConfig.APPLICATION_ID)
        if (TokenStore(context).read() == accountToken) context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().putString(ENABLED, sessionKey(accountToken)).apply()
    }

    suspend fun register(context: Context, deviceToken: String) = withContext(Dispatchers.IO) {
        if (!enabled(context)) return@withContext
        TokenStore(context).read()?.let { CaperApi().registerPush(it, deviceToken, BuildConfig.APPLICATION_ID) }
    }

    suspend fun disable(context: Context, accountToken: String?) = withContext(Dispatchers.IO) {
        if (!BuildConfig.FIREBASE_ENABLED || accountToken == null) return@withContext
        val preferences = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
        if (preferences.getString(ENABLED, null) != sessionKey(accountToken)) return@withContext
        preferences.edit().remove(ENABLED).apply()
        FirebaseMessaging.getInstance().isAutoInitEnabled = false
        CaperNotifications.cancelAll(context)
        withTimeoutOrNull(10_000) {
            val deviceToken = runCatching { FirebaseMessaging.getInstance().token.await() }.getOrNull()
            if (deviceToken != null) runCatching { CaperApi().unregisterPush(accountToken, deviceToken, BuildConfig.APPLICATION_ID) }
        }
    }
}

class CaperMessagingService : FirebaseMessagingService() {
    override fun onNewToken(token: String) {
        CoroutineScope(Dispatchers.IO).launch { runCatching { PushRegistration.register(applicationContext, token) } }
    }

    override fun onMessageReceived(message: RemoteMessage) {
        // Provider queues can outlive logout or an account switch: only the sign-in
        // session that turned notifications on shows them. The server already skips
        // requests, blocks, mutes and levels, so no per-push API call is needed.
        if (!PushRegistration.enabled(this)) return
        // Reads on another device: clear their notifications here (the app may be closed) and refresh an open app.
        // FCM calls this off the main thread and allows it about ten seconds, so it waits here, bounded.
        if (PushBadgeSync.parse(message.data) != null) {
            PushActivity.received.tryEmit(Unit)
            runBlocking { withTimeoutOrNull(8_000) { CaperNotifications.reconcileRead(applicationContext) } }
            return
        }
        // A deleted message takes its notification line back; the open app refreshes unread state.
        PushRetraction.parse(message.data)?.let { retraction ->
            CaperNotifications.retract(this, retraction)
            PushActivity.received.tryEmit(Unit)
            return
        }
        val payload = PushPayload.parse(message.data) ?: return
        PushActivity.received.tryEmit(Unit)
        // Do Not Disturb: unread state still refreshes (above), but nothing is shown.
        if (DoNotDisturbGate.active(this)) return
        // A DM call rings (in the open app too, even with that DM on screen) for what is left of its ring.
        if (payload.call) {
            val now = System.currentTimeMillis()
            IncomingCall.from(payload, message.sentTime.takeIf { it > 0 }, now)?.let { IncomingCalls.ring(this, it) }
            return
        }
        if (ForegroundConversation.id == payload.tag) return
        CaperNotifications.show(this, payload)
    }
}
