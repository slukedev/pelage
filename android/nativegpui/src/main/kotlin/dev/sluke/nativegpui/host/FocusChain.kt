package dev.sluke.nativegpui.host

/** The `FOCUS_NEXT` chain between hosted fields, kept pure for tests. */
internal object FocusChain {
    /**
     * The first field after `from` that can take focus, following `links`. Fields that cannot are
     * passed over; a chain that loops back ends.
     */
    fun next(from: Long, links: Map<Long, Long>, available: (Long) -> Boolean): Long? {
        val seen = HashSet<Long>()
        seen += from
        var id = links[from]
        while (id != null && seen.add(id)) {
            if (available(id)) return id
            id = links[id]
        }
        return null
    }
}
