package com.gepsoft.tinker

/**
 * How a speech model's download resumes (core/src/speech.rs `plan`, the same rules): an
 * interrupted download is kept as `<id>.bin.part` and asked for again with a `Range` header;
 * what the server answers says whether to add to the file or to start over.
 */
internal object RangeReply {
    enum class Plan {
        /** 206 from where we asked: add to the kept file. */
        Append,
        /** 200 (the server ignored the range) or no bytes kept: the whole file, from the start. */
        Fresh,
        /** 206 from somewhere else, or of another file, or 416: throw the kept bytes away and ask again from 0. */
        Restart,
        /** 416 with the whole file already kept: nothing to fetch. */
        Complete,
        /** Anything else. */
        Failed,
    }

    /** The `Range` header to ask for the file from `offset` (none from 0). */
    fun header(offset: Long): String? = if (offset > 0) "bytes=$offset-" else null

    /** `bytes 100-199/200` → (100, 200); the total is null for `*`. Null when it is not a range. */
    fun parse(contentRange: String?): Pair<Long, Long?>? {
        val m = Regex("""^\s*bytes\s+(\d+)-(\d+)/(\d+|\*)\s*$""").find(contentRange ?: return null) ?: return null
        return m.groupValues[1].toLong() to m.groupValues[3].toLongOrNull()
    }

    /** What a reply (`status`, its `Content-Range`) to a request from `offset` means for the kept file of a model of `size` bytes. */
    fun plan(size: Long, offset: Long, status: Int, contentRange: String?): Plan = when {
        status == 206 && offset > 0 -> {
            val range = parse(contentRange)
            if (range == null || range.first != offset || (range.second != null && range.second != size)) Plan.Restart else Plan.Append
        }
        status == 200 || status == 206 -> Plan.Fresh
        // (not with nothing kept: a model the person added, of no known size, has to come first)
        status == 416 && offset == size && offset > 0 -> Plan.Complete
        status == 416 -> Plan.Restart
        else -> Plan.Failed
    }
}
