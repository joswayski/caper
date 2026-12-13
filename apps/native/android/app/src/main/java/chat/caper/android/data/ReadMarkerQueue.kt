package chat.caper.android.data

import java.math.BigInteger

/**
 * Read markers for each conversation go one request at a time: a sequence that arrives while one is in flight
 * waits, and once it finishes only the highest that waited goes next. [T] is what a request needs besides the
 * sequence (a channel's space). Main thread only.
 */
internal class ReadMarkerQueue<T> {
    private val inFlight = HashSet<String>()
    private val waiting = HashMap<String, Pair<String, T>>()

    /** True when [seq] for conversation [id] goes now; otherwise it waits for the request in flight. */
    fun start(id: String, seq: String, extra: T): Boolean {
        if (inFlight.add(id)) return true
        val queued = waiting[id]
        if (queued == null || BigInteger(seq) > BigInteger(queued.first)) waiting[id] = seq to extra
        return false
    }

    /** [id]'s request finished, landed or not: the highest sequence that waited for it, to [start] next. */
    fun finish(id: String): Pair<String, T>? {
        inFlight.remove(id)
        return waiting.remove(id)
    }

    /** Mark unread: a newer position waiting to go would move it forward again. */
    fun discard(id: String) {
        waiting.remove(id)
    }

    /** Signing in or out: nothing is in flight for the next account. */
    fun clear() {
        inFlight.clear()
        waiting.clear()
    }
}
