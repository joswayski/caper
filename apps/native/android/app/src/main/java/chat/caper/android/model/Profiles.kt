package chat.caper.android.model

import kotlinx.serialization.Serializable

/**
 * A person's current public profile: a `profile.updated` event from the gateway's `profiles`
 * subscription, or your own account. Absent picture fields mean the picture was removed;
 * absent names (never sent today) keep what each copy has.
 */
@Serializable data class ProfilePerson(
    val id: String,
    val username: String? = null,
    val displayName: String? = null,
    val avatarId: Int? = null,
    val avatarAsset: String? = null,
    val avatarUrl: String? = null,
    val admin: Boolean? = null,
) {
    /**
     * The picture a retained copy (showing [asset] at [url]) takes. With [keepSignedUrl], a copy
     * that already names this picture keeps its own URL, which may have been signed more recently.
     */
    internal fun picture(asset: String?, url: String?, keepSignedUrl: Boolean): Pair<String?, String?> = when {
        avatarAsset == null -> null to null
        keepSignedUrl && asset == avatarAsset && url != null -> asset to url
        else -> avatarAsset to avatarUrl
    }
}

/** One event from the gateway's `profiles` subscription. */
sealed interface ProfileEvent {
    /** `profile.updated`: someone who shares a space or DM with you (or you, on another device). */
    data class Person(val person: ProfilePerson) : ProfileEvent
    /** `space.updated`: a space you are in was renamed or its icon changed. */
    data class SpaceChanged(val space: Space) : ProfileEvent
    /** `space.permissions`: roles, member roles, overwrites or grants changed in that space; reload it for fresh bits. */
    data class SpacePermissions(val spaceId: String) : ProfileEvent
    /** `direct.updated`: a group DM was created, renamed, or had members added/removed. */
    data class DirectUpdated(val conversationId: String) : ProfileEvent
    /** `read.updated`: another device marked a channel, DM, or thread read/unread. */
    data class ReadUpdated(val spaceId: String?, val channelId: String, val threadRootId: String?) : ProfileEvent
    /**
     * `notifications.updated`: your account-level notification settings (level, phone choice,
     * voice starts, Do Not Disturb) were saved, here or on another device. [settings] has no overrides.
     */
    data class NotificationsChanged(val settings: NotificationSettings) : ProfileEvent
    /** `draft.updated`: one of your drafts was saved, on another device or (an echo) this one. */
    data class DraftUpdated(val draft: ServerDraft) : ProfileEvent
    /** `scheduled.updated`: one of your scheduled messages was scheduled, moved, canceled, sent or failed, anywhere. */
    data class ScheduledUpdated(val scheduled: ScheduledMessage) : ProfileEvent
}

fun Account.profile(): ProfilePerson = ProfilePerson(id, username, displayName, avatarId, avatarAsset, avatarUrl)

// Server lists (members, invitations, DM peers, people, blocks) return each person's current profile.
fun Member.profile(): ProfilePerson = ProfilePerson(id, username, displayName, avatarId, avatarAsset, avatarUrl, admin)
fun DirectPeer.profile(): ProfilePerson = ProfilePerson(id, username, displayName, avatarId, avatarAsset, avatarUrl, admin)
fun Person.profile(): ProfilePerson = ProfilePerson(id, username, displayName, avatarId, avatarAsset, avatarUrl, admin)
fun BlockedAccount.profile(): ProfilePerson = ProfilePerson(id, username, displayName, avatarId, avatarAsset, avatarUrl)

/** Every author [ChatMessage.withPerson] rewrites: its own, the pinner, thread participants, the reply reference's and the forwarded original's. */
fun ChatMessage.authors(): Sequence<ChatAuthor> = sequence {
    yield(author)
    pin?.let { yield(it.author) }
    thread?.let { yieldAll(it.participants) }
    replyTo?.let { yield(it.author) }
    forward?.message?.let { yieldAll(it.authors()) }
}

/**
 * Of [fetched] (current profiles a server list just returned), the people a retained copy in this
 * state or in [cached] conversations still shows with another name, username or picture: a
 * `profile.updated` missed while the gateway was away, since there is no replay. Your own copies
 * follow the account instead ([withAccountProfile]).
 */
fun AppUiState.staleProfiles(fetched: List<ProfilePerson>, cached: Collection<ChatHistory> = emptyList()): List<ProfilePerson> {
    val current = fetched.filter { it.id != account?.id }.associateBy { it.id }
    if (current.isEmpty()) return emptyList()
    val stale = linkedMapOf<String, ProfilePerson>()
    fun compare(id: String, username: String?, name: String, avatarId: Int?, asset: String?) {
        val person = current[id] ?: return
        if (id in stale) return
        if (username != null && person.username != null && username != person.username ||
            person.displayName != null && name != person.displayName ||
            person.avatarId != null && avatarId != person.avatarId || asset != person.avatarAsset) stale[id] = person
    }
    fun member(value: Member) = compare(value.id, value.username, value.displayName, value.avatarId, value.avatarAsset)
    fun message(value: ChatMessage) = value.authors().forEach { compare(it.id, null, it.name, it.avatarId, it.avatarAsset) }
    selectedSpace?.members?.forEach(::member)
    (channelGrants + pendingChannelInvitations + pendingSpaceInvitations).forEach(::member)
    directConversations.forEach { conversation -> conversation.people.forEach { compare(it.id, it.username, it.displayName, it.avatarId, it.avatarAsset) } }
    people?.forEach { compare(it.id, it.username, it.displayName, it.avatarId, it.avatarAsset) }
    blocks.forEach { compare(it.id, it.username, it.displayName, it.avatarId, it.avatarAsset) }
    messages.forEach(::message)
    pinnedMessages.forEach(::message)
    cached.forEach { history -> history.messages.forEach(::message); history.pinnedMessages.forEach(::message) }
    return stale.values.toList()
}

/**
 * Reuses previously resolved collections from [previousResolved] whenever [previousRaw] holds the
 * exact same [account] and field references, avoiding full-state traversals on unrelated emissions
 * (typing, presence, voice roster, upload progress, drafts, etc.) while remaining bit-for-bit
 * identical to [AppUiState.withAccountProfile].
 */
internal fun AppUiState.withAccountProfile(previousRaw: AppUiState?, previousResolved: AppUiState?): AppUiState {
    val own = account ?: return this
    if (own.username == null || own.displayName == null) return this
    if (previousRaw != null && previousResolved != null &&
        previousRaw.account === own &&
        previousRaw.selectedSpace === selectedSpace &&
        previousRaw.channelGrants === channelGrants &&
        previousRaw.pendingChannelInvitations === pendingChannelInvitations &&
        previousRaw.pendingSpaceInvitations === pendingSpaceInvitations &&
        previousRaw.directConversations === directConversations &&
        previousRaw.selectedDirectId == selectedDirectId &&
        previousRaw.selectedChannel === selectedChannel &&
        previousRaw.people === people &&
        previousRaw.blocks === blocks &&
        previousRaw.messages === messages &&
        previousRaw.pinnedMessages === pinnedMessages &&
        previousRaw.pendingMessage === pendingMessage &&
        previousRaw.pinIntents === pinIntents &&
        previousRaw.replyTargets === replyTargets &&
        previousRaw.typingAuthors === typingAuthors &&
        previousRaw.feedback === feedback &&
        previousRaw.visit === visit
    ) {
        if (previousResolved === previousRaw) return this
        return copy(
            account = previousResolved.account,
            selectedSpace = previousResolved.selectedSpace,
            channelGrants = previousResolved.channelGrants,
            pendingChannelInvitations = previousResolved.pendingChannelInvitations,
            pendingSpaceInvitations = previousResolved.pendingSpaceInvitations,
            directConversations = previousResolved.directConversations,
            selectedChannel = previousResolved.selectedChannel,
            people = previousResolved.people,
            blocks = previousResolved.blocks,
            messages = previousResolved.messages,
            pinnedMessages = previousResolved.pinnedMessages,
            pendingMessage = previousResolved.pendingMessage,
            pinIntents = previousResolved.pinIntents,
            replyTargets = previousResolved.replyTargets,
            typingAuthors = previousResolved.typingAuthors,
            feedback = previousResolved.feedback,
            visit = previousResolved.visit,
        )
    }
    val reuse = previousRaw != null && previousResolved != null && previousRaw.account === own
    return withPerson(
        own.profile(),
        keepSignedUrls = true,
        previousRaw = if (reuse) previousRaw else null,
        previousResolved = if (reuse) previousResolved else null,
    )
}

/**
 * Every retained copy of [person] by account ID: the signed-in account, space and channel
 * members and invitations, DM peers (and the open DM's title), people suggestions, blocked
 * accounts, message authors including pins, thread participants, forwarded originals and reply
 * references, the pending send, reply targets, typing, and feedback reporters. Names, usernames
 * and pictures change; message text, cursors and selection never do. Pure; see
 * [withAccountProfile] for your own account.
 */
fun AppUiState.withPerson(person: ProfilePerson, keepSignedUrls: Boolean = false): AppUiState =
    withPerson(person, keepSignedUrls, previousRaw = null, previousResolved = null)

private fun AppUiState.withPerson(
    person: ProfilePerson,
    keepSignedUrls: Boolean,
    previousRaw: AppUiState?,
    previousResolved: AppUiState?,
): AppUiState {
    val id = person.id
    fun picture(asset: String?, url: String?) = person.picture(asset, url, keepSignedUrls)
    fun member(value: Member): Member {
        if (value.id != id) return value
        val username = person.username ?: value.username
        val displayName = person.displayName ?: value.displayName
        val avatarId = person.avatarId ?: value.avatarId
        val (asset, url) = picture(value.avatarAsset, value.avatarUrl)
        val admin = person.admin ?: value.admin
        if (username == value.username && displayName == value.displayName && avatarId == value.avatarId &&
            asset == value.avatarAsset && url == value.avatarUrl && admin == value.admin) return value
        return value.copy(username = username, displayName = displayName, avatarId = avatarId, avatarAsset = asset, avatarUrl = url, admin = admin)
    }
    fun peer(value: DirectPeer): DirectPeer {
        if (value.id != id) return value
        val username = person.username ?: value.username
        val displayName = person.displayName ?: value.displayName
        val avatarId = person.avatarId ?: value.avatarId
        val (asset, url) = picture(value.avatarAsset, value.avatarUrl)
        val admin = person.admin ?: value.admin
        if (username == value.username && displayName == value.displayName && avatarId == value.avatarId &&
            asset == value.avatarAsset && url == value.avatarUrl && admin == value.admin) return value
        return value.copy(username = username, displayName = displayName, avatarId = avatarId, avatarAsset = asset, avatarUrl = url, admin = admin)
    }
    val directs = if (previousRaw != null && previousResolved != null && directConversations === previousRaw.directConversations) {
        previousResolved.directConversations
    } else directConversations.mapRetaining { conversation ->
        val group = conversation.group
        when {
            group != null -> {
                val members = group.members.mapRetaining(::peer)
                // An unnamed group is titled with the other members' names, in the order they joined.
                if (members === group.members) conversation else conversation.copy(group = group.withMembers(members, account?.id))
            }
            conversation.peer?.id == id -> {
                val updated = peer(conversation.peer)
                if (updated === conversation.peer) conversation else conversation.copy(peer = updated)
            }
            else -> conversation
        }
    }
    // A DM is titled with its peer's display name, a group with its title.
    val open = selectedChannel
    val channel = if (previousRaw != null && previousResolved != null &&
        open === previousRaw.selectedChannel && selectedDirectId == previousRaw.selectedDirectId && directs === previousResolved.directConversations) {
        previousResolved.selectedChannel
    } else {
        val openDirect = directs.firstOrNull { it.id == selectedDirectId }
        if (open != null && open.direct && openDirect != null && openDirect.people.any { it.id == id } && openDirect.title != open.name) {
            open.copy(name = openDirect.title)
        } else open
    }
    val nextAccount = if (previousRaw != null && previousResolved != null && account === previousRaw.account) {
        previousResolved.account
    } else account?.let { own ->
        if (own.id != id) own else {
            val username = person.username ?: own.username
            val displayName = person.displayName ?: own.displayName
            val avatarId = person.avatarId ?: own.avatarId
            val (asset, url) = picture(own.avatarAsset, own.avatarUrl)
            if (username == own.username && displayName == own.displayName && avatarId == own.avatarId &&
                asset == own.avatarAsset && url == own.avatarUrl) own
            else own.copy(username = username, displayName = displayName, avatarId = avatarId, avatarAsset = asset, avatarUrl = url)
        }
    }
    val nextSelectedSpace = if (previousRaw != null && previousResolved != null && selectedSpace === previousRaw.selectedSpace) {
        previousResolved.selectedSpace
    } else selectedSpace?.let { detail ->
        val members = detail.members.mapRetaining(::member)
        if (members === detail.members) detail else detail.copy(members = members)
    }
    val nextChannelGrants = if (previousRaw != null && previousResolved != null && channelGrants === previousRaw.channelGrants) {
        previousResolved.channelGrants
    } else channelGrants.mapRetaining(::member)
    val nextPendingChannelInvitations = if (previousRaw != null && previousResolved != null && pendingChannelInvitations === previousRaw.pendingChannelInvitations) {
        previousResolved.pendingChannelInvitations
    } else pendingChannelInvitations.mapRetaining(::member)
    val nextPendingSpaceInvitations = if (previousRaw != null && previousResolved != null && pendingSpaceInvitations === previousRaw.pendingSpaceInvitations) {
        previousResolved.pendingSpaceInvitations
    } else pendingSpaceInvitations.mapRetaining(::member)
    val nextPeople = if (previousRaw != null && previousResolved != null && people === previousRaw.people) {
        previousResolved.people
    } else people?.mapRetaining { value ->
        if (value.id != id) value else {
            val username = person.username ?: value.username
            val displayName = person.displayName ?: value.displayName
            val avatarId = person.avatarId ?: value.avatarId
            val (asset, url) = picture(value.avatarAsset, value.avatarUrl)
            val admin = person.admin ?: value.admin
            if (username == value.username && displayName == value.displayName && avatarId == value.avatarId &&
                asset == value.avatarAsset && url == value.avatarUrl && admin == value.admin) value
            else value.copy(username = username, displayName = displayName, avatarId = avatarId, avatarAsset = asset, avatarUrl = url, admin = admin)
        }
    }
    val nextBlocks = if (previousRaw != null && previousResolved != null && blocks === previousRaw.blocks) {
        previousResolved.blocks
    } else blocks.mapRetaining { value ->
        if (value.id != id) value else {
            val username = person.username ?: value.username
            val displayName = person.displayName ?: value.displayName
            val avatarId = person.avatarId ?: value.avatarId
            val (asset, url) = picture(value.avatarAsset, value.avatarUrl)
            if (username == value.username && displayName == value.displayName && avatarId == value.avatarId &&
                asset == value.avatarAsset && url == value.avatarUrl) value
            else value.copy(username = username, displayName = displayName, avatarId = avatarId, avatarAsset = asset, avatarUrl = url)
        }
    }
    val nextMessages = when {
        previousRaw != null && previousResolved != null && messages === previousRaw.messages -> previousResolved.messages
        previousRaw != null && previousResolved != null && previousRaw.messages.size == previousResolved.messages.size -> {
            val prevRaw = previousRaw.messages
            val prevRes = previousResolved.messages
            // Reuse already-resolved entries by element identity across appends,
            // prepends, and single-message reaction/edit updates instead of
            // recursively copying every loaded message on the main thread.
            val shift = if (messages.size > prevRaw.size && prevRaw.isNotEmpty() && messages.last() === prevRaw.last()) {
                messages.size - prevRaw.size
            } else {
                0
            }
            var changed = false
            val mapped = ArrayList<ChatMessage>(messages.size)
            for (i in messages.indices) {
                val item = messages[i]
                val prevIdx = i - shift
                val next = if (prevIdx in prevRaw.indices && prevRaw[prevIdx] === item) {
                    prevRes[prevIdx]
                } else {
                    item.withPerson(person, keepSignedUrls)
                }
                if (next !== item) changed = true
                mapped.add(next)
            }
            if (changed) mapped else messages
        }
        else -> messages.mapRetaining { it.withPerson(person, keepSignedUrls) }
    }
    val nextPinnedMessages = if (previousRaw != null && previousResolved != null && pinnedMessages === previousRaw.pinnedMessages) {
        previousResolved.pinnedMessages
    } else pinnedMessages.mapRetaining { it.withPerson(person, keepSignedUrls) }
    val nextPendingMessage = if (previousRaw != null && previousResolved != null && pendingMessage === previousRaw.pendingMessage) {
        previousResolved.pendingMessage
    } else pendingMessage?.let { pending ->
        val author = pending.author?.withPerson(person, keepSignedUrls)
        if (author === pending.author) pending else pending.copy(author = author)
    }
    val nextPinIntents = if (previousRaw != null && previousResolved != null && pinIntents === previousRaw.pinIntents) {
        previousResolved.pinIntents
    } else pinIntents.mapValuesRetaining { intent ->
        val nextMessage = intent.message.withPerson(person, keepSignedUrls)
        val nextPin = intent.pin?.let { p ->
            val pa = p.author.withPerson(person, keepSignedUrls)
            if (pa === p.author) p else p.copy(author = pa)
        }
        if (nextMessage === intent.message && nextPin === intent.pin) intent else intent.copy(message = nextMessage, pin = nextPin)
    }
    val nextReplyTargets = if (previousRaw != null && previousResolved != null && replyTargets === previousRaw.replyTargets) {
        previousResolved.replyTargets
    } else replyTargets.mapValuesRetaining { reply ->
        val author = reply.author.withPerson(person, keepSignedUrls)
        if (author === reply.author) reply else reply.copy(author = author)
    }
    val nextTypingAuthors = if (previousRaw != null && previousResolved != null && typingAuthors === previousRaw.typingAuthors) {
        previousResolved.typingAuthors
    } else typingAuthors.mapRetaining { it.withPerson(person, keepSignedUrls) }
    val nextFeedback = if (previousRaw != null && previousResolved != null && feedback === previousRaw.feedback) {
        previousResolved.feedback
    } else if (feedback.reports.none { it.reporter.id == id }) feedback else {
        val reports = feedback.reports.mapRetaining { report ->
            if (report.reporter.id != id) report else {
                val reporter = report.reporter.withPerson(person, keepSignedUrls)
                if (reporter === report.reporter) report else report.copy(reporter = reporter)
            }
        }
        if (reports === feedback.reports) feedback else feedback.copy(reports = reports)
    }
    val nextVisit = if (previousRaw != null && previousResolved != null && visit === previousRaw.visit) {
        previousResolved.visit
    } else visit?.let { visiting ->
        val reporter = visiting.reporter
        if (reporter != null && reporter.id == id) {
            val updated = reporter.withPerson(person, keepSignedUrls)
            if (updated === reporter) visiting else visiting.copy(reporter = updated)
        } else visiting
    }
    if (nextAccount === account &&
        nextSelectedSpace === selectedSpace &&
        nextChannelGrants === channelGrants &&
        nextPendingChannelInvitations === pendingChannelInvitations &&
        nextPendingSpaceInvitations === pendingSpaceInvitations &&
        directs === directConversations &&
        channel === selectedChannel &&
        nextPeople === people &&
        nextBlocks === blocks &&
        nextMessages === messages &&
        nextPinnedMessages === pinnedMessages &&
        nextPendingMessage === pendingMessage &&
        nextPinIntents === pinIntents &&
        nextReplyTargets === replyTargets &&
        nextTypingAuthors === typingAuthors &&
        nextFeedback === feedback &&
        nextVisit === visit
    ) return this
    return copy(
        account = nextAccount,
        selectedSpace = nextSelectedSpace,
        channelGrants = nextChannelGrants,
        pendingChannelInvitations = nextPendingChannelInvitations,
        pendingSpaceInvitations = nextPendingSpaceInvitations,
        directConversations = directs,
        selectedChannel = channel,
        people = nextPeople,
        blocks = nextBlocks,
        messages = nextMessages,
        pinnedMessages = nextPinnedMessages,
        pendingMessage = nextPendingMessage,
        pinIntents = nextPinIntents,
        replyTargets = nextReplyTargets,
        typingAuthors = nextTypingAuthors,
        feedback = nextFeedback,
        visit = nextVisit,
    )
}

/** [transform] applied to each item, or this same list when it returned every item unchanged. */
internal inline fun <T> List<T>.mapRetaining(transform: (T) -> T): List<T> {
    var changed: ArrayList<T>? = null
    for (index in indices) {
        val item = this[index]
        val next = transform(item)
        if (changed == null && next !== item) changed = ArrayList<T>(size).also { list -> for (before in 0 until index) list.add(this[before]) }
        changed?.add(next)
    }
    return changed ?: this
}

private inline fun <K, V> Map<K, V>.mapValuesRetaining(transform: (V) -> V): Map<K, V> {
    var changed: LinkedHashMap<K, V>? = null
    for ((key, value) in this) {
        val next = transform(value)
        if (changed == null && next !== value) {
            changed = LinkedHashMap<K, V>(size).apply {
                for ((prevKey, prevValue) in this@mapValuesRetaining) {
                    if (prevKey == key) break
                    put(prevKey, prevValue)
                }
            }
        }
        changed?.put(key, next)
    }
    return changed ?: this
}

/** [person]'s name and picture on this author; other authors are returned unchanged. */
fun ChatAuthor.withPerson(person: ProfilePerson, keepSignedUrls: Boolean = false): ChatAuthor {
    if (id != person.id) return this
    val nextName = person.displayName ?: name
    val nextAvatarId = person.avatarId ?: avatarId
    val (asset, url) = person.picture(avatarAsset, avatarUrl, keepSignedUrls)
    val nextAdmin = person.admin ?: admin
    if (nextName == name && nextAvatarId == avatarId && asset == avatarAsset && url == avatarUrl && nextAdmin == admin) {
        return this
    }
    return copy(name = nextName, avatarId = nextAvatarId, avatarAsset = asset, avatarUrl = url, admin = nextAdmin)
}

/** The message's author, pinner, thread participants, reply reference and forwarded original; this message when none is [person]. */
fun ChatMessage.withPerson(person: ProfilePerson, keepSignedUrls: Boolean = false): ChatMessage {
    val nextAuthor = author.withPerson(person, keepSignedUrls)
    val nextPin = pin?.let { p ->
        val pa = p.author.withPerson(person, keepSignedUrls)
        if (pa === p.author) p else p.copy(author = pa)
    }
    val nextThread = thread?.let { summary ->
        val participants = summary.participants.mapRetaining { it.withPerson(person, keepSignedUrls) }
        if (participants === summary.participants) summary else summary.copy(participants = participants)
    }
    val nextForward = forward?.let { f ->
        val fm = f.message?.withPerson(person, keepSignedUrls)
        if (fm === f.message) f else f.copy(message = fm)
    }
    val nextReplyTo = replyTo?.let { r ->
        val ra = r.author.withPerson(person, keepSignedUrls)
        if (ra === r.author) r else r.copy(author = ra)
    }
    if (nextAuthor === author && nextPin === pin && nextThread === thread && nextForward === forward && nextReplyTo === replyTo) {
        return this
    }
    return copy(
        author = nextAuthor,
        pin = nextPin,
        thread = nextThread,
        forward = nextForward,
        replyTo = nextReplyTo,
    )
}

fun Reactor.withPerson(person: ProfilePerson): Reactor {
    if (id != person.id) return this
    val nextUsername = person.username ?: username
    val nextDisplayName = person.displayName ?: displayName
    val nextAvatarId = person.avatarId ?: avatarId
    val (asset, url) = person.picture(avatarAsset, avatarUrl, keepSignedUrl = false)
    if (nextUsername == username && nextDisplayName == displayName && nextAvatarId == avatarId &&
        asset == avatarAsset && url == avatarUrl) return this
    return copy(username = nextUsername, displayName = nextDisplayName, avatarId = nextAvatarId, avatarAsset = asset, avatarUrl = url)
}

/** Who reacted, with [person]'s current name and picture. */
fun ReactorList.withPerson(person: ProfilePerson): ReactorList {
    val next = reactions.mapRetaining { group ->
        val authors = group.authors.mapRetaining { it.withPerson(person) }
        if (authors === group.authors) group else group.copy(authors = authors)
    }
    return if (next === reactions) this else copy(reactions = next)
}

fun FeedbackReporter.withPerson(person: ProfilePerson, keepSignedUrls: Boolean = false): FeedbackReporter {
    if (id != person.id) return this
    val nextUsername = person.username ?: username
    val nextDisplayName = person.displayName ?: displayName
    val nextAvatarId = person.avatarId ?: avatarId
    val (asset, url) = person.picture(avatarAsset, avatarUrl, keepSignedUrls)
    if (nextUsername == username && nextDisplayName == displayName && nextAvatarId == avatarId &&
        asset == avatarAsset && url == avatarUrl) return this
    return copy(username = nextUsername, displayName = nextDisplayName, avatarId = nextAvatarId, avatarAsset = asset, avatarUrl = url)
}

/** A loaded or cached conversation page with [person]'s current name and picture. */
fun ChatHistory.withPerson(person: ProfilePerson, keepSignedUrls: Boolean = false): ChatHistory {
    val nextMessages = messages.mapRetaining { it.withPerson(person, keepSignedUrls) }
    val nextPinned = pinnedMessages.mapRetaining { it.withPerson(person, keepSignedUrls) }
    return if (nextMessages === messages && nextPinned === pinnedMessages) this else copy(messages = nextMessages, pinnedMessages = nextPinned)
}

/**
 * `space.updated`: that space's name and icon in the rail, invitations, the open space (header,
 * Manage space), a visit's title and the Feedback inbox's reports. A space you don't have changes nothing.
 */
fun AppUiState.withSpace(changed: Space): AppUiState {
    fun merge(space: Space) = if (space.id != changed.id) space
        else space.copy(name = changed.name, iconAsset = changed.iconAsset, iconUrl = changed.iconUrl)
    return copy(
        spaces = spaces.map(::merge),
        invitations = invitations.map(::merge),
        notificationInvitation = notificationInvitation?.let(::merge),
        selectedSpace = selectedSpace?.let { detail -> if (detail.space.id == changed.id) detail.copy(space = merge(detail.space)) else detail },
        visit = visit?.let { open -> if (open.spaceId == changed.id) open.copy(spaceName = changed.name) else open },
        feedback = if (feedback.reports.none { it.space?.id == changed.id }) feedback else feedback.copy(reports = feedback.reports.map { report ->
            report.space?.takeIf { it.id == changed.id }?.let { report.copy(space = it.copy(name = changed.name)) } ?: report
        }),
    )
}
