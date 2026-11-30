package chat.caper.android.data

import chat.caper.android.model.Member
import chat.caper.android.model.MemberPage
import chat.caper.android.model.SpaceDetail

/** Members past the first page watched live by id, per presence subscription (the gateway's limit). */
internal const val PRESENCE_CHUNK = 100

/**
 * Members past the first page that get live status: 4 subscriptions of [PRESENCE_CHUNK]. A gateway connection
 * allows 32 subscriptions and closes past that; with chat, profiles, the first page's presence and up to 24
 * voice channels, 4 more is the most that fits. Loaded members beyond these list under "More members".
 */
internal const val EXTRA_WATCHED = 400

/** Web's `paged`: the space payload lists only the first page of a larger space. Old servers send no count. */
internal fun membersPaged(detail: SpaceDetail): Boolean = !detail.space.demo && (detail.memberCount ?: 0) > detail.members.size

/**
 * A large space's member list past the space payload's first page, like Discord's lazy member list
 * (web's MemberPresence): later pages load as the list reaches its end, and search asks the server.
 * [statuses] holds the live status of [watched] members, which the first page's presence doesn't cover.
 */
data class MemberPages(
    val spaceId: String,
    /** Members from later pages, in server order, never repeating the first page's. */
    val extra: List<Member> = emptyList(),
    /** The next page's `after`; null once everyone is loaded. */
    val next: String?,
    val loading: Boolean = false,
    /** The search (trimmed, lowercase) [found] answers; [found] is null until the server does. */
    val query: String = "",
    val found: List<Member>? = null,
    val statuses: Map<String, String> = emptyMap(),
) {
    /** With [page] appended: new members only, and its cursor. */
    internal fun appended(page: MemberPage, firstPage: Set<String>): MemberPages {
        val known = HashSet(firstPage).apply { extra.forEach { add(it.id) } }
        return copy(extra = extra + page.members.filter { known.add(it.id) }, next = page.next, loading = false)
    }

    /** The server's answer to [query], or null while it is still searching (or for another query). */
    internal fun results(query: String): List<Member>? = found?.takeIf { this.query == searchKey(query) }

    /**
     * Who gets live status by id: the search's results while one is open ([query]), otherwise the later pages;
     * outside the first page and at most [EXTRA_WATCHED], in order (so appending keeps earlier subscriptions).
     */
    internal fun watched(firstPage: Set<String>): List<String> {
        val listed = if (query.isEmpty()) extra else found.orEmpty()
        return listed.asSequence().map { it.id }.filter { it !in firstPage }.distinct().take(EXTRA_WATCHED).toList()
    }
}

/** How a member search is sent and matched: trimmed and lowercase. */
internal fun searchKey(query: String): String = query.trim().lowercase()

/** A paged space's starting point: the first page is the payload's, so the next starts after its last username. */
internal fun initialMemberPages(detail: SpaceDetail): MemberPages? =
    if (membersPaged(detail)) MemberPages(detail.space.id, next = detail.members.lastOrNull()?.username) else null

/** [pages] when they belong to [detail]'s space and it is still paged, else a fresh start (null for small spaces). */
internal fun currentMemberPages(detail: SpaceDetail, pages: MemberPages?): MemberPages? =
    if (!membersPaged(detail)) null else pages?.takeIf { it.spaceId == detail.space.id } ?: initialMemberPages(detail)

/**
 * The members the list shows for [query]: the server's results when paged and searching (null while it answers,
 * shown as "Searching…"), otherwise everything loaded, filtered by name or username like before.
 */
internal fun shownMembers(detail: SpaceDetail, pages: MemberPages?, query: String): List<Member>? {
    val filter = query.trim()
    if (pages != null && filter.isNotEmpty()) return pages.results(query)
    val loaded = if (pages == null || pages.extra.isEmpty()) detail.members else detail.members + pages.extra
    return if (filter.isEmpty()) loaded
    else loaded.filter { it.displayName.contains(filter, ignoreCase = true) || it.username.contains(filter, ignoreCase = true) }
}

/** The ids in subscriptions of at most [PRESENCE_CHUNK]. */
internal fun presenceChunks(ids: List<String>): List<List<String>> = ids.take(EXTRA_WATCHED).chunked(PRESENCE_CHUNK)
