package com.gepsoft.tinker

import android.content.Context
import android.database.Cursor
import android.database.sqlite.SQLiteCursor
import android.database.sqlite.SQLiteDatabase
import android.util.Base64
import android.util.Xml
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import org.xmlpull.v1.XmlPullParser
import uniffi.tinker_ffi.ConnectorTool
import uniffi.tinker_ffi.ToolOutcome
import java.io.ByteArrayInputStream
import java.io.File
import java.math.BigDecimal
import java.nio.ByteBuffer
import java.nio.charset.CharacterCodingException
import java.nio.charset.CodingErrorAction
import java.time.Duration
import java.time.LocalDateTime
import java.time.LocalTime
import java.time.format.DateTimeFormatter
import java.util.UUID
import java.util.zip.ZipInputStream

// CSV and Excel files attached to a request, as the desktop's src-tauri/src/tabular.rs: when the
// turn starts all of them go into one SQLite database under `Databases/attached`, and the model
// reads it with `sqlite_schema` and `sqlite_query` (the desktop's SQLite connector,
// src-tauri/src/connectors/sqlite.rs), read-only and without asking.
//
// Every sheet (or the CSV file) becomes a table. The first non-empty row names the columns; a
// column whose values are all whole numbers is INTEGER, all numbers REAL, anything else TEXT.
// Empty cells are NULL. Legacy `.xls` (binary) is not read here: it is attached as a stored file.

object Tabular {
    /** The files that become a database when attached. */
    fun isTabular(name: String) = name.substringAfterLast('.', "").lowercase() in setOf("csv", "xlsx", "xlsm")

    /** Where the databases made for a turn's attached spreadsheets go (the desktop's `attached_dir`). */
    fun attachedFolder(context: Context) = File(Databases.folder(context), "attached")

    /** How long a turn's database is kept (later turns of the conversation may still query it). */
    private const val ATTACHED_DAYS = 7L

    /** One table written to the database. */
    data class TableInfo(val name: String, val columns: Int, val rows: Int)

    /** A sheet as read: its name and rows of cells (the header row first), each null, Long,
     *  Double or String. CSV cells are all text (`typed` false) until `write` knows which
     *  columns are numbers; Excel cells come with their types. */
    private class Sheet(var name: String, val rows: List<List<Any?>>, val typed: Boolean)

    /** Write the data of several CSV and Excel files (name, bytes) to one new SQLite file at
     *  `path`. A workbook with a single sheet, like a CSV file, gives a table named after the
     *  file. Returns each table with the file it came from, and the files that could not be
     *  read ("name: why"). Throws when nothing could be. */
    fun createCombined(files: List<Pair<String, ByteArray>>, path: File): Pair<List<Pair<String, TableInfo>>, List<String>> {
        val sheets = mutableListOf<Sheet>()
        val from = mutableListOf<String>()
        val failed = mutableListOf<String>()
        for ((name, bytes) in files) {
            try {
                val read = read(name, bytes).filter { it.rows.isNotEmpty() }
                if (read.isEmpty()) {
                    failed += "$name: The file has no data."
                    continue
                }
                if (read.size == 1) read[0].name = stem(name)
                read.forEach { _ -> from += name }
                sheets += read
            } catch (e: TabularError) {
                failed += "$name: ${e.message}"
            }
        }
        if (sheets.isEmpty()) throw TabularError(failed.joinToString("; "))
        return from.zip(build(sheets, path)) to failed
    }

    private class TabularError(message: String) : Exception(message)

    /** The sheets of `name` (a CSV file has one). */
    private fun read(name: String, bytes: ByteArray): List<Sheet> = when (name.substringAfterLast('.', "").lowercase()) {
        "csv" -> listOf(readCsv(stem(name), bytes))
        "xlsx", "xlsm" -> readExcel(bytes)
        else -> throw TabularError("Only CSV and Excel files can become a database.")
    }

    private fun stem(name: String): String {
        val base = name.substringAfterLast('/').substringAfterLast('\\')
        val dot = base.lastIndexOf('.')
        return if (dot > 0) base.substring(0, dot) else base
    }

    /** Write the non-empty `sheets` to a new SQLite file at `path`, replacing any file there. */
    private fun build(sheets: List<Sheet>, path: File): List<TableInfo> {
        val kept = sheets.filter { it.rows.isNotEmpty() }
        if (kept.isEmpty()) throw TabularError("The file has no data.")
        path.parentFile?.mkdirs()
        // Build next to the target and move it in place, so a failure leaves any earlier database as it was.
        val tmp = File(path.path + ".tmp")
        tmp.delete()
        try {
            val tables = write(tmp, kept)
            File(tmp.path + "-journal").delete()
            path.delete()
            if (!tmp.renameTo(path)) throw TabularError("Could not save ${path.path}.")
            return tables
        } catch (e: Exception) {
            tmp.delete()
            File(tmp.path + "-journal").delete()
            throw e as? TabularError ?: TabularError(e.message ?: e.toString())
        }
    }

    private fun write(path: File, sheets: List<Sheet>): List<TableInfo> {
        // No `android_metadata` table: the model sees only the sheets.
        val db = SQLiteDatabase.openDatabase(path.path, null,
            SQLiteDatabase.OPEN_READWRITE or SQLiteDatabase.CREATE_IF_NECESSARY or SQLiteDatabase.NO_LOCALIZED_COLLATORS)
        val taken = mutableListOf<String>()
        val tables = mutableListOf<TableInfo>()
        db.use {
            db.beginTransaction()
            try {
                for (sheet in sheets) {
                    // A cell as a number, if it is one.
                    val number = { v: Any? ->
                        when (v) {
                            is Long, is Double -> v
                            is String -> if (sheet.typed) null else csvNumber(v)
                            else -> null
                        }
                    }
                    val header = sheet.rows.first()
                    val data = sheet.rows.drop(1)
                    val width = maxOf(header.size, data.maxOfOrNull { it.size } ?: 0)
                    val columns = columnNames(header, width)
                    val table = unique(sheet.name, "table", taken)
                    val types = (0 until width).map { columnType(data, it, number) }
                    val defs = columns.zip(types).joinToString(", ") { (c, t) -> "${quote(c)} $t" }
                    db.execSQL("CREATE TABLE ${quote(table)} ($defs)")
                    val insert = db.compileStatement("INSERT INTO ${quote(table)} VALUES (${List(width) { "?" }.joinToString(", ")})")
                    for (row in data) {
                        insert.clearBindings()
                        for (i in 0 until width) {
                            val cell = row.getOrNull(i)
                            // Numbers in number columns; text columns keep what the file says ("12e45" stays an ID).
                            when (val v = if (types[i] != "TEXT") number(cell) ?: cell else cell) {
                                null -> insert.bindNull(i + 1)
                                is Long -> insert.bindLong(i + 1, v)
                                is Double -> insert.bindDouble(i + 1, v)
                                else -> insert.bindString(i + 1, v.toString())
                            }
                        }
                        insert.executeInsert()
                    }
                    insert.close()
                    tables += TableInfo(table, width, data.size)
                }
                db.setTransactionSuccessful()
            } finally {
                db.endTransaction()
            }
        }
        return tables
    }

    /** INTEGER when every value is a whole number, REAL when every value is a number, TEXT
     *  otherwise (or when the column is empty). */
    private fun columnType(rows: List<List<Any?>>, i: Int, number: (Any?) -> Any?): String {
        var kind: String? = null
        for (row in rows) {
            val v = row.getOrNull(i) ?: continue
            kind = when (number(v)) {
                null -> return "TEXT"
                is Long -> if (kind == null || kind == "INTEGER") "INTEGER" else "REAL"
                else -> "REAL"
            }
        }
        return kind ?: "TEXT"
    }

    /** Names from the header row: blank ones become `column_N`, repeats get `_2`, `_3`, …. */
    private fun columnNames(header: List<Any?>, width: Int): List<String> {
        val taken = mutableListOf<String>()
        return (0 until width).map { i ->
            val name = when (val v = header.getOrNull(i)) {
                is String -> v.trim()
                is Long -> v.toString()
                is Double -> if (v.isFinite()) BigDecimal(v.toString()).toPlainString() else v.toString()
                else -> ""
            }
            unique(name, "column_${i + 1}", taken)
        }
    }

    /** `name` (or `fallback` when blank), made distinct from `taken` ignoring case. */
    private fun unique(name: String, fallback: String, taken: MutableList<String>): String {
        val base = name.trim().ifEmpty { fallback }
        var candidate = base
        var n = 2
        while (taken.any { it.equals(candidate, ignoreCase = true) }) candidate = "${base}_${n++}"
        taken += candidate
        return candidate
    }

    private fun quote(ident: String) = "\"" + ident.replace("\"", "\"\"") + "\""

    // MARK: CSV

    private fun readCsv(name: String, raw: ByteArray): Sheet {
        val bytes = if (raw.size >= 3 && raw[0] == 0xEF.toByte() && raw[1] == 0xBB.toByte() && raw[2] == 0xBF.toByte()) raw.copyOfRange(3, raw.size) else raw
        // Excel saves CSV in the system code page; read what isn't UTF-8 as Latin-1.
        val text = try {
            Charsets.UTF_8.newDecoder().onMalformedInput(CodingErrorAction.REPORT).onUnmappableCharacter(CodingErrorAction.REPORT)
                .decode(ByteBuffer.wrap(bytes)).toString()
        } catch (e: CharacterCodingException) {
            String(bytes, Charsets.ISO_8859_1)
        }
        // The separator the first line uses most (the last of a tie, as the desktop picks it).
        val first = text.lineSequence().firstOrNull() ?: ""
        var delimiter = ','
        var most = -1
        for (d in ",;\t|") {
            val count = first.count { it == d }
            if (count >= most) { most = count; delimiter = d }
        }
        val rows = mutableListOf<List<Any?>>()
        for (record in csvRecords(text, delimiter)) {
            val row = record.map { if (it.isBlank()) null else it }
            if (row.any { it != null }) rows += row
        }
        return Sheet(name, rows, typed = false)
    }

    /** The records of RFC 4180 text: fields in double quotes may hold the separator, line
     *  breaks and doubled quotes; lines end with \n, \r\n or \r; blank lines are skipped. */
    private fun csvRecords(text: String, delimiter: Char): List<List<String>> {
        val records = mutableListOf<List<String>>()
        var record = mutableListOf<String>()
        val field = StringBuilder()
        var quoted = false
        // Whether the line has anything yet (a blank line is not a record).
        var started = false
        // A quote opens a quoted field only at the field's start; later it is just a character.
        var fieldStart = true
        var i = 0
        fun endRecord() {
            if (started) {
                record.add(field.toString())
                records += record
            }
            record = mutableListOf()
            field.setLength(0)
            started = false
            fieldStart = true
        }
        while (i < text.length) {
            val c = text[i]
            if (quoted) {
                if (c == '"') {
                    if (i + 1 < text.length && text[i + 1] == '"') { field.append('"'); i++ } else quoted = false
                } else {
                    field.append(c)
                }
            } else if (c == '"' && fieldStart) {
                quoted = true
                started = true
                fieldStart = false
            } else when (c) {
                delimiter -> { record.add(field.toString()); field.setLength(0); started = true; fieldStart = true }
                '\r' -> { endRecord(); if (i + 1 < text.length && text[i + 1] == '\n') i++ }
                '\n' -> endRecord()
                else -> { field.append(c); started = true; fieldStart = false }
            }
            i++
        }
        endRecord()
        return records
    }

    /** A CSV field as a number when it reads as one; codes with leading zeros ("007") are not numbers. */
    private fun csvNumber(s: String): Any? {
        val t = s.trim()
        val digits = t.trimStart('-', '+')
        val leadingZero = digits.length > 1 && digits.startsWith("0") && !digits.startsWith("0.")
        val numeric = t.all { it in '0'..'9' || it in "+-.eE" } && t.any { it in '0'..'9' }
        if (numeric && !leadingZero) {
            t.toLongOrNull()?.let { return it }
            t.toDoubleOrNull()?.let { return it }
        }
        return null
    }

    // MARK: Excel (.xlsx, .xlsm: a zip of XML)

    private fun readExcel(bytes: ByteArray): List<Sheet> {
        val parts = try {
            unzip(bytes)
        } catch (e: Exception) {
            throw TabularError("The Excel file could not be read: ${e.message ?: e}")
        }
        val workbook = parts["xl/workbook.xml"] ?: throw TabularError("The Excel file could not be read: it has no workbook.")
        val rels = parts["xl/_rels/workbook.xml.rels"]?.let { relationships(it) } ?: emptyMap()
        val strings = parts["xl/sharedStrings.xml"]?.let { sharedStrings(it) } ?: emptyList()
        val dates = parts["xl/styles.xml"]?.let { dateStyles(it) } ?: emptyList()
        val (list, date1904) = sheetList(workbook)
        val sheets = mutableListOf<Sheet>()
        for ((name, rel) in list) {
            val target = rels[rel] ?: continue
            val path = if (target.startsWith("/")) target.drop(1) else "xl/" + target.removePrefix("./")
            // Chart sheets and dialogs have no cells.
            if (!path.contains("worksheets/")) continue
            val xml = parts[path] ?: throw TabularError("Sheet $name could not be read: it is missing.")
            val rows = try {
                cells(xml, strings, dates, date1904)
            } catch (e: Exception) {
                throw TabularError("Sheet $name could not be read: ${e.message ?: e}")
            }
            sheets += Sheet(name, rows, typed = true)
        }
        return sheets
    }

    private fun unzip(bytes: ByteArray): Map<String, ByteArray> {
        val parts = mutableMapOf<String, ByteArray>()
        ZipInputStream(ByteArrayInputStream(bytes)).use { zip ->
            while (true) {
                val entry = zip.nextEntry ?: break
                val name = entry.name.removePrefix("/")
                if (name.startsWith("xl/") && (name.endsWith(".xml") || name.endsWith(".rels"))) parts[name] = zip.readBytes()
            }
        }
        if (parts.isEmpty()) throw TabularError("it is not an Excel workbook")
        return parts
    }

    private fun parser(xml: ByteArray): XmlPullParser = Xml.newPullParser().apply { setInput(ByteArrayInputStream(xml), null) }

    /** A tag's name without its namespace prefix (`x:c` is `c`). */
    private val XmlPullParser.local get() = name.substringAfter(':')

    private fun XmlPullParser.attr(local: String): String? =
        (0 until attributeCount).firstOrNull { getAttributeName(it).substringAfter(':') == local }?.let { getAttributeValue(it) }

    /** Excel's escapes for characters XML cannot hold (`_x000D_`). */
    private val ESCAPE = Regex("_x([0-9A-Fa-f]{4})_")

    private fun unescape(s: String) = if (!s.contains("_x")) s else ESCAPE.replace(s) { it.groupValues[1].toInt(16).toChar().toString() }

    /** The sheets in order (name, relationship id), and whether dates count from 1904. */
    private fun sheetList(xml: ByteArray): Pair<List<Pair<String, String>>, Boolean> {
        val p = parser(xml)
        val list = mutableListOf<Pair<String, String>>()
        var date1904 = false
        while (p.next() != XmlPullParser.END_DOCUMENT) {
            if (p.eventType != XmlPullParser.START_TAG) continue
            when (p.local) {
                "workbookPr" -> date1904 = p.attr("date1904").let { it == "1" || it == "true" }
                "sheet" -> {
                    val id = p.attr("id") ?: continue
                    list += (p.attr("name") ?: "") to id
                }
            }
        }
        return list to date1904
    }

    private fun relationships(xml: ByteArray): Map<String, String> {
        val p = parser(xml)
        val out = mutableMapOf<String, String>()
        while (p.next() != XmlPullParser.END_DOCUMENT) {
            if (p.eventType == XmlPullParser.START_TAG && p.local == "Relationship") {
                val id = p.attr("Id") ?: continue
                out[id] = p.attr("Target") ?: continue
            }
        }
        return out
    }

    private fun sharedStrings(xml: ByteArray): List<String> {
        val p = parser(xml)
        val out = mutableListOf<String>()
        val text = StringBuilder()
        // Phonetic runs (`rPh`) are a reading aid, not the text.
        var phonetic = false
        while (p.next() != XmlPullParser.END_DOCUMENT) {
            when (p.eventType) {
                XmlPullParser.START_TAG -> when (p.local) {
                    "si" -> text.setLength(0)
                    "rPh" -> phonetic = true
                    "t" -> if (!phonetic) text.append(p.nextText())
                }
                XmlPullParser.END_TAG -> when (p.local) {
                    "si" -> out += unescape(text.toString())
                    "rPh" -> phonetic = false
                }
            }
        }
        return out
    }

    /** What each cell style shows a number as: a date, a duration or a plain number. */
    private enum class Display { NUMBER, DATE, DURATION }

    private fun dateStyles(xml: ByteArray): List<Display> {
        val p = parser(xml)
        val formats = mutableMapOf<Int, String>()
        val styles = mutableListOf<Display>()
        var inCellXfs = false
        while (p.next() != XmlPullParser.END_DOCUMENT) {
            when (p.eventType) {
                XmlPullParser.START_TAG -> when (p.local) {
                    "numFmt" -> p.attr("numFmtId")?.toIntOrNull()?.let { formats[it] = p.attr("formatCode") ?: "" }
                    "cellXfs" -> inCellXfs = true
                    "xf" -> if (inCellXfs) {
                        val id = p.attr("numFmtId")?.toIntOrNull() ?: 0
                        styles += formats[id]?.let { shownBy(it) } ?: when (id) {
                            in 14..22, in 27..36, 45, 47, in 50..58 -> Display.DATE
                            46 -> Display.DURATION
                            else -> Display.NUMBER
                        }
                    }
                }
                XmlPullParser.END_TAG -> if (p.local == "cellXfs") inCellXfs = false
            }
        }
        return styles
    }

    /** A custom number format shows a date when it has day, month, year, hour or second
     *  codes outside quotes, escapes and brackets; `[h]`, `[m]` and `[s]` make it a duration. */
    private fun shownBy(code: String): Display {
        var i = 0
        var date = false
        while (i < code.length) {
            when (val c = code[i]) {
                '\\', '_', '*' -> i++
                '"' -> { val end = code.indexOf('"', i + 1); i = if (end < 0) code.length else end }
                '[' -> {
                    val end = code.indexOf(']', i + 1).let { if (it < 0) code.length else it }
                    val inside = code.substring(i + 1, end).lowercase()
                    if (inside.isNotEmpty() && inside.all { it in "hms" }) return Display.DURATION
                    i = end
                }
                ';' -> break // the format for positive numbers decides
                else -> if (c.lowercaseChar() in "dmyhs") date = true
            }
            i++
        }
        return if (date) Display.DATE else Display.NUMBER
    }

    /** The rows of a worksheet, from the first used row and column, empty rows left out. */
    private fun cells(xml: ByteArray, strings: List<String>, styles: List<Display>, date1904: Boolean): List<List<Any?>> {
        val p = parser(xml)
        val rows = mutableListOf<MutableMap<Int, Any?>>()
        var row: MutableMap<Int, Any?>? = null
        var column = -1
        var type = "n"
        var style = 0
        var value: String? = null
        var inline: StringBuilder? = null
        while (p.next() != XmlPullParser.END_DOCUMENT) {
            when (p.eventType) {
                XmlPullParser.START_TAG -> when (p.local) {
                    "row" -> { row = mutableMapOf(); column = -1 }
                    "c" -> {
                        column = p.attr("r")?.let { columnIndex(it) } ?: (column + 1)
                        type = p.attr("t") ?: "n"
                        style = p.attr("s")?.toIntOrNull() ?: 0
                        value = null
                        inline = null
                    }
                    "v" -> value = p.nextText()
                    "is" -> inline = StringBuilder()
                    "t" -> inline?.append(p.nextText())
                }
                XmlPullParser.END_TAG -> when (p.local) {
                    "c" -> {
                        val v = cellValue(type, value, inline?.toString(), styles.getOrNull(style) ?: Display.NUMBER, strings, date1904)
                        if (v != null) row?.set(column, v)
                    }
                    "row" -> { row?.let { if (it.isNotEmpty()) rows += it }; row = null }
                }
            }
        }
        if (rows.isEmpty()) return emptyList()
        val first = rows.minOf { it.keys.minOrNull() ?: 0 }
        val last = rows.maxOf { it.keys.maxOrNull() ?: 0 }
        return rows.map { r -> (first..last).map { r[it] } }
    }

    /** `C12` is column 2. */
    private fun columnIndex(ref: String): Int? {
        var n = 0
        for (c in ref) {
            if (c !in 'A'..'Z' && c !in 'a'..'z') break
            n = n * 26 + (c.uppercaseChar() - 'A' + 1)
        }
        return if (n == 0) null else n - 1
    }

    private fun cellValue(type: String, v: String?, inline: String?, shown: Display, strings: List<String>, date1904: Boolean): Any? {
        val text: String? = when (type) {
            "s" -> v?.trim()?.toIntOrNull()?.let { strings.getOrNull(it) }
            "inlineStr" -> inline?.let { unescape(it) }
            "str", "d" -> v?.let { unescape(it) }
            "b" -> return v?.trim()?.let { if (it == "1" || it == "true") 1L else 0L }
            "e" -> return null
            else -> {
                val f = v?.trim()?.toDoubleOrNull() ?: return null
                return when (shown) {
                    Display.DATE -> excelDate(f, date1904) ?: f
                    Display.DURATION -> f
                    Display.NUMBER -> if (f % 1.0 == 0.0 && kotlin.math.abs(f) < 9e15) f.toLong() else f
                }
            }
        }
        return if (text.isNullOrBlank()) null else text
    }

    private val DAY = DateTimeFormatter.ofPattern("yyyy-MM-dd")
    private val MOMENT = DateTimeFormatter.ofPattern("yyyy-MM-dd HH:mm:ss")

    /** A date serial as text: `2024-03-01`, or with the time when it has one. Serials count
     *  days from 1899-12-30, keeping Excel's 29 February 1900 (or from 1904). */
    private fun excelDate(serial: Double, date1904: Boolean): String? {
        if (!serial.isFinite() || serial < 0 || serial > 2_958_466) return null
        val days = if (date1904) serial + 1462 else if (serial >= 60) serial else serial + 1
        val t = LocalDateTime.of(1899, 12, 30, 0, 0).plus(Duration.ofMillis(Math.round(days * 86_400_000)))
        return if (t.toLocalTime() == LocalTime.MIDNIGHT) t.format(DAY) else t.format(MOMENT)
    }

    // MARK: a turn's attached spreadsheets

    /** Put the data of the stored CSV and Excel files `files` (name, id), attached to a turn,
     *  in one new SQLite database and say what the model needs to know about it (empty when
     *  there are none). The model's text stays in English. */
    suspend fun attachDatabase(model: AppModel, files: List<Pair<String, Int>>): String {
        if (files.isEmpty()) return ""
        val context: Context = model.getApplication()
        val read = mutableListOf<Pair<String, ByteArray>>()
        val missing = mutableListOf<String>()
        for ((name, id) in files) {
            try {
                read += name to model.call { it.fileData(id) }
            } catch (e: ApiError) {
                missing += "$name: ${e.message ?: "The file's data is missing."}"
            }
        }
        val name = "attached-${UUID.randomUUID().toString().replace("-", "").take(8)}.sqlite"
        val path = File(attachedFolder(context), name)
        val built = withContext(Dispatchers.IO) {
            prune(context)
            runCatching { if (read.isEmpty()) throw TabularError("") else createCombined(read, path) }
        }
        val (tables, failed) = built.getOrElse { e ->
            path.delete()
            val why = missing + listOfNotNull(e.message?.ifEmpty { null } ?: e.toString().takeIf { e !is TabularError })
            return "\n\n(The user attached these spreadsheets, stored with their files, but they could not be put in a database: " +
                "${files.joinToString(", ") { it.first }}. ${why.joinToString("; ")})"
        }
        val out = StringBuilder(
            "\n\n(The user attached spreadsheets. Their data is in the SQLite database `$name`: call sqlite_schema and sqlite_query with `database: \"$name\"`. " +
                "These calls need no approval. The files are also stored with the user's files.)",
        )
        for ((file, t) in tables) out.append("\n- $file → table \"${t.name}\" (${t.columns} columns, ${t.rows} rows)")
        val notIn = failed + missing
        if (notIn.isNotEmpty()) out.append("\nNot in the database: ${notIn.joinToString("; ")}")
        return out.toString()
    }

    /** Delete turn databases older than `ATTACHED_DAYS`. */
    private fun prune(context: Context) {
        val oldest = System.currentTimeMillis() - ATTACHED_DAYS * 86_400_000L
        attachedFolder(context).listFiles()?.filter { it.isFile && it.lastModified() < oldest }?.forEach { it.delete() }
    }

    // MARK: the model's SQLite tools (the desktop's SQLite connector, reads only)

    private const val SCHEMA = "sqlite_schema"
    private const val QUERY = "sqlite_query"
    private const val DEFAULT_ROWS = 1000
    private const val MAX_ROWS = 10_000
    /** Stop collecting rows when their JSON gets this big, so a runaway query can't flood the model. */
    private const val MAX_BYTES = 8_000_000

    fun isTool(name: String) = name == SCHEMA || name == QUERY

    /** The databases the tools reach: a turn's attached ones (newest first), then those in `/databases`. */
    private fun databases(context: Context): List<File> {
        fun sqlite(dir: File) = (dir.listFiles() ?: emptyArray()).filter { it.isFile && it.extension.lowercase() == "sqlite" }
        return sqlite(attachedFolder(context)).sortedByDescending { it.lastModified() } +
            sqlite(Databases.folder(context)).sortedWith(compareBy(String.CASE_INSENSITIVE_ORDER) { it.name })
    }

    /** The tools for a request (none without a database, or when turned off in `/model-tools`)
     *  and the note for the system prompt. */
    fun forRequest(context: Context, off: Set<String>): Pair<List<ConnectorTool>, String> {
        val names = databases(context).map { it.name }
        if (names.isEmpty()) return emptyList<ConnectorTool>() to ""
        val database = JSONObject().put("type", "string")
            .put("description", "Which database file, by file name. Default: the newest attached one.")
        val statement = JSONObject()
            .put("sql", JSONObject().put("type", "string").put("description", "One SQL statement."))
            .put("params", JSONObject().put("type", "array").put("description",
                "Values for the placeholders, in order. Numbers, strings, booleans or null. Always pass values here instead of building them into the SQL text."))
            .put("limit", JSONObject().put("type", "integer").put("description", "Most rows to return. Default $DEFAULT_ROWS, max $MAX_ROWS."))
            .put("database", database)
        val tools = listOf(
            ConnectorTool(SCHEMA,
                "List the tables and views of the database with their columns (name, type, nullable, primary key). Use it to learn the structure before writing SQL.",
                JSONObject().put("type", "object").put("properties", JSONObject().put("database", database)).toString()),
            ConnectorTool(QUERY,
                "Run ONE read-only statement (SELECT, WITH, VALUES, EXPLAIN, PRAGMA) and get the rows as objects keyed by column name. Use `?` placeholders with `params`. Integers and reals come back as numbers, text as strings, binary as base64 strings.",
                JSONObject().put("type", "object").put("properties", statement).put("required", JSONArray().put("sql")).toString()),
        ).filter { it.name !in off }
        if (tools.isEmpty()) return emptyList<ConnectorTool>() to ""
        val note = "- SQLite (local database files, read only: spreadsheets the user attached, and databases made from CSV and Excel files). " +
            "Call sqlite_schema first to learn the tables, then sqlite_query, always with `params` placeholders (?) for values; pass `database` (a file name): " +
            "${names.joinToString(", ")}. These calls need no approval.\n"
        return tools to note
    }

    /** Run `sqlite_schema` or `sqlite_query`; the answer goes back to the model as JSON text. */
    suspend fun runTool(context: Context, name: String, input: String): ToolOutcome = withContext(Dispatchers.IO) {
        try {
            val args = runCatching { JSONObject(input) }.getOrDefault(JSONObject())
            val file = pick(context, args.opt("database"))
            val db = SQLiteDatabase.openDatabase(file.path, null, SQLiteDatabase.OPEN_READONLY or SQLiteDatabase.NO_LOCALIZED_COLLATORS)
            val out = db.use { if (name == SCHEMA) schema(it) else query(it, args) }
            var text = out.toString()
            if (text.length > 100_000) text = text.take(100_000) + "\n…[truncated]"
            ToolOutcome(text, false)
        } catch (e: Exception) {
            // SQLite's own message (a bad column, a syntax error) is what the model needs to fix the call.
            ToolOutcome(e.message ?: e.toString(), true)
        }
    }

    /** The database the model asked for (the newest attached one when it named none). */
    private fun pick(context: Context, wanted: Any?): File {
        val all = databases(context)
        val w = (wanted as? String)?.trim().orEmpty()
        if (w.isEmpty()) return all.firstOrNull() ?: throw TabularError("There are no databases.")
        return all.firstOrNull { it.name.equals(w, ignoreCase = true) }
            ?: throw TabularError("`$w` is not one of the databases: ${all.joinToString(", ") { it.name }}.")
    }

    private fun schema(db: SQLiteDatabase): JSONObject {
        val entries = db.rawQuery(
            "SELECT name, type FROM sqlite_master WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%' AND name != 'android_metadata' ORDER BY type, name", null,
        ).use { c -> buildList { while (c.moveToNext()) add(c.getString(0) to c.getString(1)) } }
        val tables = JSONArray()
        for ((name, kind) in entries) {
            val columns = JSONArray()
            db.rawQuery("PRAGMA table_info(${quote(name)})", null).use { c ->
                while (c.moveToNext()) columns.put(JSONObject().put("name", c.getString(1)).put("type", c.getString(2) ?: "")
                    .put("nullable", c.getInt(3) == 0).put("primary_key", c.getInt(5) > 0))
            }
            tables.put(JSONObject().put("schema", JSONObject.NULL).put("name", name)
                .put("type", if (kind == "view") "VIEW" else "TABLE").put("columns", columns))
        }
        return JSONObject().put("tables", tables)
    }

    private val READS = listOf("select", "with", "values", "explain", "pragma")

    private fun query(db: SQLiteDatabase, args: JSONObject): JSONObject {
        val raw = args.opt("sql") as? String ?: throw TabularError("Missing string argument `sql`.")
        val sql = raw.trim().trimEnd { it == ';' || it.isWhitespace() }
        if (sql.isEmpty()) throw TabularError("`sql` is empty.")
        val params = when (val p = args.opt("params")) {
            null, JSONObject.NULL -> JSONArray()
            is JSONArray -> p
            else -> throw TabularError("`params` must be an array.")
        }
        val limit = (args.opt("limit") as? Number)?.toLong()?.coerceIn(1, MAX_ROWS.toLong())?.toInt() ?: DEFAULT_ROWS
        if (leadingWord(sql) !in READS) {
            throw TabularError("`query` only runs reads (${READS.joinToString(", ").uppercase()}). These databases are read only.")
        }
        // The values bound with their types (rawQuery binds only strings).
        val factory = SQLiteDatabase.CursorFactory { _, driver, table, q ->
            for (i in 0 until params.length()) {
                when (val v = params.opt(i)) {
                    null, JSONObject.NULL -> q.bindNull(i + 1)
                    is Boolean -> q.bindLong(i + 1, if (v) 1 else 0)
                    is Int, is Long -> q.bindLong(i + 1, (v as Number).toLong())
                    is Number -> q.bindDouble(i + 1, v.toDouble())
                    else -> q.bindString(i + 1, v.toString())
                }
            }
            SQLiteCursor(driver, table, q)
        }
        val columns = JSONArray()
        val rows = JSONArray()
        var truncated = false
        db.rawQueryWithFactory(factory, sql, null, "").use { c ->
            val names = c.columnNames
            names.forEach { columns.put(it) }
            var bytes = 0
            while (c.moveToNext()) {
                if (rows.length() >= limit || bytes > MAX_BYTES) { truncated = true; break }
                val row = JSONObject()
                for (i in names.indices) {
                    var key = names[i]
                    var n = 2
                    while (row.has(key)) key = "${names[i]}_${n++}"
                    val v: Any = when (c.getType(i)) {
                        Cursor.FIELD_TYPE_NULL -> JSONObject.NULL
                        Cursor.FIELD_TYPE_INTEGER -> c.getLong(i)
                        Cursor.FIELD_TYPE_FLOAT -> c.getDouble(i).let { if (it.isFinite()) it else JSONObject.NULL }
                        Cursor.FIELD_TYPE_BLOB -> Base64.encodeToString(c.getBlob(i), Base64.NO_WRAP)
                        else -> c.getString(i)
                    }
                    bytes += key.length + v.toString().length
                    row.put(key, v)
                }
                rows.put(row)
            }
        }
        return JSONObject().put("columns", columns).put("row_count", rows.length()).put("truncated", truncated).put("rows", rows)
    }

    /** The first word of `sql`, past leading comments, lowercased. */
    private fun leadingWord(sql: String): String {
        var s = sql.trimStart()
        while (true) {
            s = when {
                s.startsWith("--") -> s.substringAfter('\n', "").trimStart()
                s.startsWith("/*") -> s.substringAfter("*/", "").trimStart()
                else -> break
            }
        }
        return s.takeWhile { it.isLetter() }.lowercase()
    }
}
