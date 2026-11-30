package chat.caper.android

import chat.caper.android.data.*
import chat.caper.android.model.*
import java.io.IOException
import java.util.UUID
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

internal data class ProfileMessageDraft(
    val text: String = "",
    val files: List<DraftAttachmentUi> = emptyList(),
    val sending: Boolean = false,
    val uncertain: Boolean = false,
    /** An unconfirmed standalone GIF; Retry must preserve its exact payload. */
    val pendingGif: KlipyGif? = null,
    val pendingGifQuery: String = "",
    val error: String? = null,
    /** A voice message that didn't send (or isn't confirmed) and waits for Retry or Discard. */
    val voice: ProfileVoiceStatus? = null,
) {
    val editable: Boolean get() = !sending && !uncertain
    val canSend: Boolean get() = !sending && (pendingGif != null || ((text.isNotBlank() || files.isNotEmpty()) &&
        files.all { it.localUrl != null }))
    /** Shows Send: text, files (a staged recording is one), or a send waiting to be retried. */
    val hasSomethingToSend: Boolean get() = text.isNotBlank() || files.isNotEmpty() || pendingGif != null || uncertain || voice != null
}

/** [uncertain]: a send may have reached the server, so Retry resends the same message. */
internal data class ProfileVoiceStatus(val uncertain: Boolean) {
    val message: String get() =
        if (uncertain) "Voice message delivery isn’t confirmed. Retry resends the same message." else "Voice message didn’t send."
}

/** Profile drafts never use the active conversation's composer; only Send posts a message. */
internal class ProfileMessageDrafts(private val api: CaperApi) {
    private val mutable = MutableStateFlow<Map<String, ProfileMessageDraft>>(emptyMap())
    val state = mutable.asStateFlow()
    private val prepared = mutableMapOf<String, PreparedAttachment>()
    private val conversations = mutableMapOf<String, DirectConversation>()
    private val pending = mutableMapOf<String, PendingSendTracker>()
    private val uploader = AttachmentUploader(api)
    private val uploadLocks = mutableMapOf<String, Mutex>()
    private val voices = mutableMapOf<String, WaitingVoice>()
    /** Removed files in their grace period: still prepared and uploading, but never shown or sent. */
    private val parked = ParkedDrafts<String>()
    @Volatile private var epoch = 0L

    operator fun get(person: String): ProfileMessageDraft = mutable.value[person] ?: ProfileMessageDraft()

    /** [person]'s file [key], staged or parked. */
    private fun findFile(person: String, key: String): DraftAttachmentUi? = get(person).files.find { it.key == key } ?: parked[key]

    fun text(person: String, text: String) {
        if (!get(person).editable) return
        val limited = if (text.codePointCount(0, text.length) <= 4000) text else text.substring(0, text.offsetByCodePoints(0, 4000))
        update(person) { it.copy(text = limited, error = null) }
    }

    fun error(person: String, error: String) {
        if (get(person).editable) update(person) { it.copy(error = error) }
    }

    fun add(person: String, files: List<DraftAttachmentUi>): List<DraftAttachmentUi> {
        if (!get(person).editable) return emptyList()
        val room = AttachmentPolicy.MAX_ATTACHMENTS - get(person).files.size
        val added = files.take(room)
        update(person) { it.copy(files = it.files + added, error = if (files.size > room) "You can attach up to ${AttachmentPolicy.MAX_ATTACHMENTS} files." else null) }
        return added
    }

    fun updateFile(person: String, key: String, change: (DraftAttachmentUi) -> DraftAttachmentUi) {
        parked.update(key, change)
        mutable.update { drafts ->
            val draft = drafts[person] ?: return@update drafts
            drafts + (person to draft.copy(files = draft.files.map { file -> if (file.key == key) change(file) else file }))
        }
    }

    fun ready(person: String, key: String, file: PreparedAttachment) {
        if (findFile(person, key) != null) prepared[key] = file
    }

    /** An edited file prepares again; until then it cannot be sent. */
    fun unprepare(key: String) {
        prepared.remove(key)
    }

    fun remove(person: String, key: String): Boolean {
        if (!get(person).editable) return false
        prepared.remove(key)
        update(person) { it.copy(files = it.files.filter { file -> file.key != key }, error = null) }
        return true
    }

    /** Removes [key] but keeps it prepared and uploading (see [ParkedDrafts]); false when it must be released now. */
    fun park(person: String, key: String): Boolean {
        val file = get(person).files.find { it.key == key }
        if (!get(person).editable || file == null || !parked.park(person, file)) return false
        update(person) { it.copy(files = it.files.filter { staged -> staged.key != key }, error = null) }
        return true
    }

    /** Puts back the file parked for [person] from [source], at the end; null when there is none. */
    fun restore(person: String, source: String): DraftAttachmentUi? {
        if (!get(person).editable) return null
        val file = parked.restore(person, source) ?: return null
        update(person) { it.copy(files = it.files + file, error = null) }
        return file
    }

    /** Takes out parked [key] when its grace period ends, to release. */
    fun release(key: String): DraftAttachmentUi? = parked.release(key)?.also { prepared.remove(key) }

    /**
     * Logout invalidates in-flight completions as well as every person's text, files, retry ID and
     * waiting voice message (returned like a file, so its upload is cancelled and its copy deleted).
     */
    fun clear(): List<DraftAttachmentUi> {
        ++epoch
        val files = mutable.value.values.flatMap { it.files } + parked.releaseAll() +
            voices.values.map { DraftAttachmentUi(it.key, VoiceMessages.LABEL, "audio", attachment = it.attachment) }
        mutable.value = emptyMap()
        prepared.clear(); conversations.clear(); pending.clear(); uploadLocks.clear(); voices.clear()
        return files
    }

    /** Selection and Send share the same resolution/upload lock, including concurrent picks. */
    suspend fun upload(
        person: String, id: String?, username: String, token: String,
        directs: () -> List<DirectConversation>, blocked: () -> Set<String>,
        keys: Set<String> = get(person).files.map { it.key }.toSet(),
        request: Long = epoch,
    ): DirectConversation = uploadLocks.getOrPut(person) { Mutex() }.withLock {
        fun writable(conversation: DirectConversation? = null) {
            if (request != epoch) throw CancellationException("Signed out.")
            val latest = directs().firstOrNull { it.id == conversation?.id } ?: conversation
            if (id in blocked() || latest?.blocked == true || latest?.peer?.id in blocked())
                throw ApiException(403, "Blocked", DM_BLOCKED)
            check(latest?.incoming != true) { "Open conversation and accept this message request before replying." }
        }
        writable()
        if (keys.isNotEmpty() && keys.none { findFile(person, it) != null }) throw CancellationException("Draft removed.")
        // A profile's message goes to the two-person DM, never a group the person is in.
        fun recipient(conversation: DirectConversation): Boolean {
            val peer = conversation.peer ?: return false
            return if (id != null) peer.id == id else peer.username.equals(username, ignoreCase = true)
        }
        val conversation = directs().firstOrNull(::recipient) ?: conversations[person] ?: run {
            val existing = api.directConversations(token).conversations.firstOrNull(::recipient)
            writable(existing)
            existing ?: api.startDirectConversation(token, username)
        }
        writable(conversation)
        require(recipient(conversation)) { "Direct message recipient mismatch." }
        conversations[person] = conversation
        uploadFiles(person, conversation.id, token, keys, request) { writable(conversation) }
        conversation
    }

    /** Exact existing conversation only: never start or accept a DM from inbox actions. */
    suspend fun activityDestination(item: ActivityItem, token: String, blocked: () -> Set<String>): String {
        val request = epoch
        require(item.canReply) { "This notification cannot be replied to." }
        item.conversationId?.let { id ->
            val direct = api.directConversations(token).conversations.firstOrNull { it.id == id }
            if (request != epoch) throw CancellationException("Signed out.")
            check(direct != null && !direct.incoming && !direct.blocked && direct.peer?.id !in blocked()) {
                "This conversation is not available for replies. Open it to review access or requests."
            }
        }
        return requireNotNull(item.conversationId ?: item.channelId)
    }

    suspend fun uploadActivity(item: ActivityItem, token: String, blocked: () -> Set<String>,
        keys: Set<String> = get(item.draftKey).files.map { it.key }.toSet(),
        request: Long = epoch,
    ): String = uploadLocks.getOrPut(item.draftKey) { Mutex() }.withLock {
        if (request != epoch) throw CancellationException("Signed out.")
        val channel = activityDestination(item, token, blocked)
        if (request != epoch) throw CancellationException("Signed out.")
        uploadFiles(item.draftKey, channel, token, keys, request) {
            if (request != epoch) throw CancellationException("Signed out.")
        }
        channel
    }

    private suspend fun uploadFiles(person: String, channel: String, token: String, keys: Set<String>, request: Long, writable: () -> Unit) {
        keys.forEach { key ->
            val file = findFile(person, key) ?: return@forEach
            val stale = file.uploadedAt?.let { System.currentTimeMillis() - it >= 23 * 60 * 60 * 1000L } == true
            // Never replace the attachments in an uncertain send's exact retry payload.
            if (file.attachment != null && (!stale || get(person).uncertain)) return@forEach
            val source = prepared[key] ?: error("Remove files that could not be prepared first.")
            writable()
            updateFile(person, key) { it.copy(attachment = null, error = null, progress = 0f) }
            file.attachment?.let { api.cancelAsset(token, it.id) }
            try {
                val attachment = uploader.upload(token, channel, source) { progress ->
                    if (request == epoch && prepared[key] === source) updateFile(person, key) { it.copy(progress = progress) }
                }
                if (request != epoch || prepared[key] !== source || findFile(person, key) == null) {
                    api.cancelAsset(token, attachment.id)
                    throw CancellationException("Draft replaced.")
                }
                try { writable() } catch (error: Throwable) {
                    api.cancelAsset(token, attachment.id)
                    throw error
                }
                updateFile(person, key) { it.copy(attachment = attachment, uploadedAt = System.currentTimeMillis(), progress = 1f) }
            } catch (error: Throwable) {
                if (error is CancellationException) throw error
                if (request == epoch && prepared[key] === source) updateFile(person, key) { it.copy(error = AttachmentPolicy.uploadErrorMessage(error)) }
                throw error
            }
        }
    }

    suspend fun send(
        person: String, id: String?, username: String, token: String,
        session: suspend () -> Pair<String, ChatAuthor>,
        directs: () -> List<DirectConversation>, blocked: () -> Set<String>,
        gif: KlipyGif? = null,
        gifQuery: String = "",
    ): Pair<DirectConversation, ChatMessage>? {
        val result = sendResolved(person, id, username, token, session, directs, blocked, gif, gifQuery, null) ?: return null
        return requireNotNull(result.first) to result.second
    }

    suspend fun sendActivity(item: ActivityItem, token: String, session: suspend () -> Pair<String, ChatAuthor>,
        blocked: () -> Set<String>, gif: KlipyGif? = null, gifQuery: String = "",
    ): ChatMessage? = sendResolved(item.draftKey, null, "", token, session, { emptyList() }, blocked, gif, gifQuery, item)?.second

    private suspend fun sendResolved(
        person: String, id: String?, username: String, token: String,
        session: suspend () -> Pair<String, ChatAuthor>, directs: () -> List<DirectConversation>, blocked: () -> Set<String>,
        gif: KlipyGif?, gifQuery: String, activity: ActivityItem?,
    ): Pair<DirectConversation?, ChatMessage>? {
        val draft = get(person)
        if ((gif != null && !draft.editable) || (gif == null && !draft.canSend)) return null
        val media = draft.pendingGif ?: gif
        val shareQuery = if (draft.pendingGif != null) draft.pendingGifQuery else gifQuery
        val request = epoch
        fun current() { if (request != epoch) throw CancellationException("Signed out.") }
        fun writable(conversation: DirectConversation? = null) {
            current()
            if (id in blocked() || conversation?.blocked == true || conversation?.peer?.id in blocked())
                throw ApiException(403, "Blocked", DM_BLOCKED)
            check(conversation?.incoming != true) { "Open conversation and accept this message request before replying." }
        }
        val tracker = pending.getOrPut(person) { PendingSendTracker() }
        var operation: PendingSend? = null
        var uploading = false
        update(person) { it.copy(sending = true, error = null) }
        try {
            writable()
            check(media != null || draft.files.all { prepared[it.key] != null }) { "Remove files that could not be prepared first." }
            val (capability, author) = session()
            current()
            uploading = media == null && draft.files.isNotEmpty()
            val keys = if (media != null) emptySet() else draft.files.map { it.key }.toSet()
            val conversation = if (activity == null) upload(person, id, username, token, directs, blocked, keys = keys) else null
            val channel = if (activity != null) uploadActivity(activity, token, blocked, keys) else requireNotNull(conversation).id
            uploading = false
            writable(conversation)
            if (draft.uncertain) check(tracker.retrying(channel, author) != null) { "The conversation changed. The previous send is still unconfirmed." }
            val quote = if (activity != null && activity.threadRootId == null && !draft.uncertain) {
                val original = api.history(token, channel, around = activity.messageId).messages.firstOrNull { it.id == activity.messageId }
                current()
                check(original != null && original.deletedAt == null) { "The original message is no longer available." }
                MessageReply(original.id, original.author, original.content.text, original.content.attachments.isNotEmpty(), original.threadRootId,
                    mentions = original.content.mentions)
            } else null
            operation = tracker.begin(channel, author, if (media != null) "" else draft.text, if (media != null) emptyList() else get(person).files.map { requireNotNull(it.attachment).id },
                threadRootId = activity?.threadRootId, replyTo = quote,
                spoilerAttachmentIds = if (media != null) emptyList() else get(person).files.filter { it.spoiler }.map { requireNotNull(it.attachment).id }, gif = media) {}
            val message = api.sendMessage(token, capability, channel, author, operation.id, operation.text, operation.attachmentIds,
                threadRootId = operation.threadRootId, replyToId = operation.replyTo?.id,
                spoilerAttachmentIds = operation.spoilerAttachmentIds, gif = operation.gif)
            current()
            check(tracker.confirm(message) != null) { "Could not confirm delivery. Retry sends the same message safely." }
            if (media == null) draft.files.forEach { prepared.remove(it.key) }
            // A voice message waiting for Retry stays with the person.
            if (media != null) update(person) { it.copy(sending = false, uncertain = false, pendingGif = null, pendingGifQuery = "", error = null) }
            else mutable.update { drafts -> drafts[person]?.voice?.let { drafts + (person to ProfileMessageDraft(voice = it)) } ?: (drafts - person) }
            pending.remove(person)
            conversations.remove(person)
            return conversation to message
        } catch (error: Throwable) {
            if (error is CancellationException) throw error
            current()
            val definitive = error is ApiException && classifySendFailure(error.status) != SendFailure.UNKNOWN
            if (definitive) operation?.let { tracker.definitiveFailure(it.id) }
            update(person) { it.copy(
                uncertain = if (operation == null) draft.uncertain else !definitive,
                pendingGif = if (operation == null) draft.pendingGif else if (!definitive) media else null,
                pendingGifQuery = if (operation == null) draft.pendingGifQuery else if (!definitive && media != null) shareQuery else "",
                error = (error as? ApiException)?.code?.let(::directMessageError)
                    ?: if (uploading && error !is IllegalStateException) AttachmentPolicy.uploadErrorMessage(error) else friendlyError(error),
            ) }
            return null
        } finally {
            if (request == epoch && person in mutable.value) update(person) { it.copy(sending = false) }
        }
    }

    /**
     * Sends a recorded voice message ([voice], prepared with `voice = true`, its working copy
     * under [key]) to this person's DM on its own, through the same voice upload as the
     * conversation composers. The typed text, staged files and any unconfirmed text send stay as
     * they are; the DM is resolved and checked exactly as for Send. One waits at a time: a send
     * that fails or whose outcome is unknown keeps the recording for [retryVoice] or [discardVoice].
     */
    suspend fun sendVoice(
        person: String, id: String?, username: String, token: String, key: String, voice: PreparedAttachment,
        session: suspend () -> Pair<String, ChatAuthor>,
        directs: () -> List<DirectConversation>, blocked: () -> Set<String>,
    ): Pair<DirectConversation, ChatMessage>? {
        if (!voice.voice || person in voices || !get(person).editable) return null
        voices[person] = WaitingVoice(key, voice)
        val result = deliverVoice(person, id, username, token, session, directs, blocked) ?: return null
        return requireNotNull(result.first) to result.second
    }

    /** Sends the waiting voice message again: the same upload, and the same message once a send may have arrived. */
    suspend fun retryVoice(
        person: String, id: String?, username: String, token: String,
        session: suspend () -> Pair<String, ChatAuthor>,
        directs: () -> List<DirectConversation>, blocked: () -> Set<String>,
    ): Pair<DirectConversation, ChatMessage>? {
        if (person !in voices || get(person).sending) return null
        val result = deliverVoice(person, id, username, token, session, directs, blocked) ?: return null
        return requireNotNull(result.first) to result.second
    }

    suspend fun activityVoice(item: ActivityItem, token: String, session: suspend () -> Pair<String, ChatAuthor>,
        blocked: () -> Set<String>, recording: Pair<String, PreparedAttachment>? = null,
    ): Pair<DirectConversation?, ChatMessage>? {
        val person = item.draftKey
        if (recording != null) {
            if (!recording.second.voice || person in voices || !get(person).editable) return null
            voices[person] = WaitingVoice(recording.first, recording.second)
        }
        if (person !in voices || get(person).sending) return null
        return deliverVoice(person, null, "", token, session, { emptyList() }, blocked, item)
    }

    /** The working-copy key of [person]'s waiting voice message, if one waits. */
    fun voiceKey(person: String): String? = voices[person]?.key

    /** Drops the waiting voice message: its reservation is cancelled; returns its key so the caller deletes the file. */
    suspend fun discardVoice(person: String, token: String?): String? {
        if (get(person).sending) return null
        val waiting = voices.remove(person) ?: return null
        update(person) { it.copy(voice = null) }
        dropIfEmpty(person)
        waiting.attachment?.let { if (token != null) api.cancelAsset(token, it.id) }
        return waiting.key
    }

    private suspend fun deliverVoice(
        person: String, id: String?, username: String, token: String,
        session: suspend () -> Pair<String, ChatAuthor>,
        directs: () -> List<DirectConversation>, blocked: () -> Set<String>,
        activity: ActivityItem? = null,
    ): Pair<DirectConversation?, ChatMessage>? {
        val waiting = voices[person] ?: return null
        val request = epoch
        fun current() { if (request != epoch) throw CancellationException("Signed out.") }
        update(person) { it.copy(sending = true, error = null) }
        try {
            val (capability, author) = session()
            current()
            val conversation = if (activity == null) upload(person, id, username, token, directs, blocked, keys = emptySet(), request = request) else null
            val channel = if (activity != null) activityDestination(activity, token, blocked) else requireNotNull(conversation).id
            current()
            // Once a send may have arrived, a retry repeats it exactly: same conversation, file and ID.
            if (waiting.clientMessageId != null) check(waiting.conversationId == channel) {
                "The conversation changed. The previous voice message is still unconfirmed."
            }
            val stale = waiting.clientMessageId == null && System.currentTimeMillis() - waiting.uploadedAt >= 23 * 60 * 60 * 1000L
            if (waiting.attachment == null || stale) {
                waiting.attachment?.let { api.cancelAsset(token, it.id) }
                waiting.attachment = null
                waiting.attachment = uploader.upload(token, channel, waiting.file)
                waiting.uploadedAt = System.currentTimeMillis()
                current()
            }
            val attachment = requireNotNull(waiting.attachment)
            val clientMessageId = waiting.clientMessageId ?: UUID.randomUUID().also {
                waiting.clientMessageId = it
                waiting.conversationId = channel
            }
            val send = suspend { api.sendMessage(token, capability, channel, author, clientMessageId, "", listOf(attachment.id),
                threadRootId = activity?.threadRootId, replyToId = if (activity?.threadRootId == null) activity?.messageId else null) }
            // Retried once after a lost response, like the composers' sends.
            val message = try { send() } catch (error: IOException) {
                if (error is ApiException) throw error
                delay(250)
                send()
            }
            current()
            voices.remove(person)
            update(person) { it.copy(voice = null) }
            dropIfEmpty(person)
            return conversation to message
        } catch (error: Throwable) {
            if (error is CancellationException) throw error
            current()
            val refused = error is ApiException && classifySendFailure(error.status) != SendFailure.UNKNOWN
            if (refused) {
                // A definitive refusal drops the recording and says why; nothing was or will be sent.
                voices.remove(person)
                waiting.attachment?.let { api.cancelAsset(token, it.id) }
                update(person) { it.copy(voice = null, error = (error as ApiException).code?.let(::directMessageError) ?: friendlyError(error)) }
            } else {
                update(person) { it.copy(voice = ProfileVoiceStatus(uncertain = waiting.clientMessageId != null)) }
            }
            return null
        } finally {
            if (request == epoch && person in mutable.value) update(person) { it.copy(sending = false) }
        }
    }

    /** A draft with nothing left in it (no text, files, error or waiting voice message) goes away. */
    private fun dropIfEmpty(person: String) {
        mutable.update { drafts ->
            val draft = drafts[person] ?: return@update drafts
            if (draft.text.isEmpty() && draft.files.isEmpty() && !draft.uncertain && draft.error == null && draft.voice == null) drafts - person
            else drafts
        }
    }

    /** A recording kept after a failed send: its file, upload and (once a send may have arrived) message ID. */
    private class WaitingVoice(val key: String, val file: PreparedAttachment) {
        var attachment: ChatAttachment? = null
        var uploadedAt = 0L
        var clientMessageId: UUID? = null
        var conversationId: String? = null
    }

    private fun update(person: String, change: (ProfileMessageDraft) -> ProfileMessageDraft) {
        mutable.update { it + (person to change(it[person] ?: ProfileMessageDraft())) }
    }
}
