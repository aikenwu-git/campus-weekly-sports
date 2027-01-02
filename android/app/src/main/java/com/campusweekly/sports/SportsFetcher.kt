package com.campusweekly.sports

import android.text.Html
import org.json.JSONArray
import org.json.JSONObject
import java.net.HttpURLConnection
import java.net.InetSocketAddress
import java.net.Proxy
import java.net.URI
import java.net.URL
import java.time.LocalDate
import java.time.ZoneId
import java.time.ZonedDateTime
import java.time.format.DateTimeFormatter
import java.time.temporal.ChronoUnit
import java.util.concurrent.Callable
import java.util.concurrent.Executors

object SportsFetcher {
    private val LOCAL_ZONE = ZoneId.of("Asia/Shanghai")
    private const val TIMEOUT_MS = 10_000
    private const val USER_AGENT =
        "Mozilla/5.0 (Linux; Android 14; Mobile) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Mobile Safari/537.36"
    private const val LOL_API_KEY = "0TvQnueqKa5mxJntVWt0w4LpLfEkrV1Ta8rQBb9Z"
    private val DATE_FMT = DateTimeFormatter.ofPattern("yyyy-MM-dd")
    private val COMPACT_FMT = DateTimeFormatter.ofPattern("yyyyMMdd")
    private val TS_FMT = DateTimeFormatter.ofPattern("yyyy-MM-dd HH:mm:ss")

    private fun httpGetText(urlStr: String, proxyUrl: String = "", extraHeaders: Map<String, String> = emptyMap()): String {
        val url = URL(urlStr)
        val p = proxyUrl.trim()
        val conn = if (p.isNotEmpty()) {
            val normalized = if ("://" in p) p else "http://$p"
            val uri = URI(normalized)
            val host = uri.host
            val port = if (uri.port > 0) uri.port else 7890
            if (!host.isNullOrEmpty()) {
                val type = if (uri.scheme.equals("socks", true) || uri.scheme.equals("socks5", true)) Proxy.Type.SOCKS else Proxy.Type.HTTP
                url.openConnection(Proxy(type, InetSocketAddress(host, port))) as HttpURLConnection
            } else {
                url.openConnection() as HttpURLConnection
            }
        } else {
            url.openConnection() as HttpURLConnection
        }
        conn.requestMethod = "GET"
        conn.connectTimeout = TIMEOUT_MS
        conn.readTimeout = TIMEOUT_MS
        conn.instanceFollowRedirects = true
        conn.setRequestProperty("User-Agent", USER_AGENT)
        conn.setRequestProperty("Accept", "application/json, text/html, application/xml, */*")
        for ((k, v) in extraHeaders) conn.setRequestProperty(k, v)
        try {
            if (conn.responseCode !in 200..299) throw RuntimeException("HTTP ${conn.responseCode}")
            return conn.inputStream.use { it.readBytes() }.toString(Charsets.UTF_8)
        } finally {
            conn.disconnect()
        }
    }

    private fun httpGetJson(urlStr: String, proxyUrl: String = "", extraHeaders: Map<String, String> = emptyMap()): JSONObject =
        JSONObject(httpGetText(urlStr, proxyUrl, extraHeaders))

    private fun isWithinDays(dateStr: String?, days: Int, now: ZonedDateTime): Boolean {
        if (dateStr.isNullOrBlank() || dateStr.length < 10) return false
        return try {
            val d = LocalDate.parse(dateStr.take(10), DATE_FMT)
            ChronoUnit.DAYS.between(d, now.toLocalDate()) in -1L..days.toLong()
        } catch (_: Throwable) {
            false
        }
    }

    private fun fmtPts(v: Double): String = if (v == v.toLong().toDouble()) v.toLong().toString() else v.toString()

    private fun unescapeHtml(s: String): String = try {
        Html.fromHtml(s, Html.FROM_HTML_MODE_LEGACY).toString()
    } catch (_: Throwable) {
        s
    }

    // 1. F1
    private fun fetchF1(days: Int, proxyUrl: String): Pair<JSONObject, JSONObject> {
        val t0 = System.nanoTime()
        val now = ZonedDateTime.now(LOCAL_ZONE)
        var seasonUsed = now.year.toString()
        try {
            var drvJson = httpGetJson("https://api.jolpi.ca/ergast/f1/$seasonUsed/driverStandings.json", proxyUrl)
            var drvLists = drvJson.optJSONObject("MRData")?.optJSONObject("StandingsTable")?.optJSONArray("StandingsLists") ?: JSONArray()
            if (drvLists.length() == 0) {
                seasonUsed = (now.year - 1).toString()
                drvJson = httpGetJson("https://api.jolpi.ca/ergast/f1/$seasonUsed/driverStandings.json", proxyUrl)
                drvLists = drvJson.optJSONObject("MRData")?.optJSONObject("StandingsTable")?.optJSONArray("StandingsLists") ?: JSONArray()
            }

            val pool = Executors.newFixedThreadPool(2)
            val conJson: JSONObject
            val raceJson: JSONObject
            try {
                val fCon = pool.submit(Callable { httpGetJson("https://api.jolpi.ca/ergast/f1/$seasonUsed/constructorStandings.json", proxyUrl) })
                val fRace = pool.submit(Callable { httpGetJson("https://api.jolpi.ca/ergast/f1/$seasonUsed/last/results.json", proxyUrl) })
                conJson = fCon.get()
                raceJson = fRace.get()
            } finally {
                pool.shutdownNow()
            }

            val driverStandings = JSONArray()
            if (drvLists.length() > 0) {
                val rows = drvLists.getJSONObject(0).optJSONArray("DriverStandings") ?: JSONArray()
                for (i in 0 until rows.length()) {
                    val row = rows.getJSONObject(i)
                    val drv = row.optJSONObject("Driver") ?: JSONObject()
                    val consArr = row.optJSONArray("Constructors")
                    val cons = if (consArr != null && consArr.length() > 0) consArr.getJSONObject(0) else JSONObject()
                    val teamEn = cons.optString("name")
                    val (teamCn, teamColor) = SportsTranslations.translateF1Team(teamEn)
                    val given = drv.optString("givenName")
                    val family = drv.optString("familyName")
                    driverStandings.put(
                        JSONObject().apply {
                            put("position", row.optString("position").toIntOrNull() ?: 0)
                            put("code", drv.optString("code").ifBlank { family.take(3).uppercase() })
                            put("number", drv.optString("permanentNumber"))
                            put("driver_cn", SportsTranslations.translateF1Driver(given, family))
                            put("driver_en", "$given $family".trim())
                            put("team_cn", teamCn)
                            put("team_en", teamEn)
                            put("team_color", teamColor)
                            put("points", row.optString("points").toDoubleOrNull() ?: 0.0)
                            put("wins", row.optString("wins").toIntOrNull() ?: 0)
                        }
                    )
                }
            }

            val constructorStandings = JSONArray()
            val conLists = conJson.optJSONObject("MRData")?.optJSONObject("StandingsTable")?.optJSONArray("StandingsLists") ?: JSONArray()
            if (conLists.length() > 0) {
                val rows = conLists.getJSONObject(0).optJSONArray("ConstructorStandings") ?: JSONArray()
                for (i in 0 until rows.length()) {
                    val row = rows.getJSONObject(i)
                    val cons = row.optJSONObject("Constructor") ?: JSONObject()
                    val teamEn = cons.optString("name")
                    val (teamCn, teamColor) = SportsTranslations.translateF1Team(teamEn)
                    constructorStandings.put(
                        JSONObject().apply {
                            put("position", row.optString("position").toIntOrNull() ?: 0)
                            put("team_cn", teamCn)
                            put("team_en", teamEn)
                            put("team_color", teamColor)
                            put("points", row.optString("points").toDoubleOrNull() ?: 0.0)
                            put("wins", row.optString("wins").toIntOrNull() ?: 0)
                        }
                    )
                }
            }

            val raceResults = JSONArray()
            val lastRace = JSONObject().apply {
                put("season", seasonUsed)
                put("round", "")
                put("race_cn", "")
                put("race_en", "")
                put("circuit", "")
                put("date", "")
                put("results", raceResults)
            }
            val races = raceJson.optJSONObject("MRData")?.optJSONObject("RaceTable")?.optJSONArray("Races") ?: JSONArray()
            if (races.length() > 0) {
                val race = races.getJSONObject(0)
                val raceEn = race.optString("raceName")
                lastRace.put("round", race.optString("round"))
                lastRace.put("race_en", raceEn)
                lastRace.put("race_cn", SportsTranslations.translateF1Race(raceEn))
                lastRace.put("circuit", race.optJSONObject("Circuit")?.optString("circuitName").orEmpty())
                lastRace.put("date", race.optString("date"))
                val resArr = race.optJSONArray("Results") ?: JSONArray()
                for (i in 0 until resArr.length()) {
                    val r = resArr.getJSONObject(i)
                    val drv = r.optJSONObject("Driver") ?: JSONObject()
                    val cons = r.optJSONObject("Constructor") ?: JSONObject()
                    val teamEn = cons.optString("name")
                    val (teamCn, teamColor) = SportsTranslations.translateF1Team(teamEn)
                    val given = drv.optString("givenName")
                    val family = drv.optString("familyName")
                    val timeStr = r.optJSONObject("Time")?.optString("time").orEmpty().ifBlank { r.optString("status") }
                    raceResults.put(
                        JSONObject().apply {
                            put("position", r.optString("position").toIntOrNull() ?: 0)
                            put("code", drv.optString("code").ifBlank { family.take(3).uppercase() })
                            put("number", r.optString("number").ifBlank { drv.optString("permanentNumber") })
                            put("driver_cn", SportsTranslations.translateF1Driver(given, family))
                            put("driver_en", "$given $family".trim())
                            put("team_cn", teamCn)
                            put("team_en", teamEn)
                            put("team_color", teamColor)
                            put("time", timeStr)
                            put("points", r.optString("points").toDoubleOrNull() ?: 0.0)
                            put("grid", r.optString("grid").toIntOrNull() ?: 0)
                        }
                    )
                }
            }

            val allLines = mutableListOf<String>()
            if (raceResults.length() > 0) {
                val p3 = (0 until minOf(3, raceResults.length())).joinToString("、") { i ->
                    val x = raceResults.getJSONObject(i)
                    "第${i + 1}名${x.optString("driver_cn")}（${x.optString("team_cn")}）"
                }
                allLines.add("F1 ${seasonUsed}赛季${lastRace.optString("race_cn")}完赛：前三名为${p3}。")
            }
            if (driverStandings.length() > 0) {
                val t3 = (0 until minOf(3, driverStandings.length())).joinToString("、") { i ->
                    val d = driverStandings.getJSONObject(i)
                    "${d.optString("driver_cn")}（${fmtPts(d.optDouble("points"))}分）"
                }
                allLines.add("F1 ${seasonUsed}赛季车手积分榜前三：${t3}。")
            }
            if (constructorStandings.length() > 0) {
                val t3 = (0 until minOf(3, constructorStandings.length())).joinToString("、") { i ->
                    val c = constructorStandings.getJSONObject(i)
                    "${c.optString("team_cn")}（${fmtPts(c.optDouble("points"))}分）"
                }
                allLines.add("F1 ${seasonUsed}赛季车队积分榜前三：${t3}。")
            }

            val latestDate = lastRace.optString("date")
            val active = isWithinDays(latestDate, days, now)
            val ms = (System.nanoTime() - t0) / 1_000_000
            val detail = if (active) {
                "${seasonUsed}赛季 · ${lastRace.optString("race_cn")} · ${driverStandings.length()}位车手/${constructorStandings.length()}车队"
            } else {
                "本周休赛（最近一站 ${latestDate.ifBlank { "-" }}）· ${driverStandings.length()}车手/${constructorStandings.length()}车队"
            }

            return JSONObject().apply {
                put("season", seasonUsed)
                put("active_this_week", active)
                put("latest_event_date", latestDate)
                put("last_race", lastRace)
                put("driver_standings", driverStandings)
                put("constructor_standings", constructorStandings)
                put("broadcast_lines", if (active) JSONArray(allLines) else JSONArray())
                put("all_broadcast_lines", JSONArray(allLines))
            } to JSONObject().apply {
                put("sport", "F1")
                put("ok", true)
                put("active_this_week", active)
                put("latest_event_date", latestDate)
                put("elapsed_ms", ms)
                put("detail", detail)
                put("error", "")
            }
        } catch (e: Throwable) {
            val ms = (System.nanoTime() - t0) / 1_000_000
            return JSONObject().apply {
                put("season", seasonUsed)
                put("active_this_week", false)
                put("latest_event_date", "")
                put("last_race", JSONObject().put("results", JSONArray()))
                put("driver_standings", JSONArray())
                put("constructor_standings", JSONArray())
                put("broadcast_lines", JSONArray())
                put("all_broadcast_lines", JSONArray())
            } to JSONObject().apply {
                put("sport", "F1")
                put("ok", false)
                put("active_this_week", false)
                put("latest_event_date", "")
                put("elapsed_ms", ms)
                put("detail", "")
                put("error", "${e.javaClass.simpleName}: ${e.message}")
            }
        }
    }

    // 2. NBA
    private fun fetchNba(days: Int, proxyUrl: String): Pair<JSONObject, JSONObject> {
        val t0 = System.nanoTime()
        val now = ZonedDateTime.now(LOCAL_ZONE)
        val count = days.coerceIn(1, 10)
        val dateStrs = List(count) { now.minusDays(it.toLong()).format(COMPACT_FMT) }
        val games = mutableListOf<JSONObject>()
        val stars = mutableListOf<JSONObject>()
        val pool = Executors.newFixedThreadPool(7)
        try {
            val tasks = dateStrs.map { ds ->
                Callable {
                    try {
                        ds to httpGetJson("https://site.api.espn.com/apis/site/v2/sports/basketball/nba/scoreboard?dates=$ds", proxyUrl)
                    } catch (_: Throwable) {
                        ds to null
                    }
                }
            }
            for (f in pool.invokeAll(tasks)) {
                val (ds, data) = f.get()
                if (data == null) continue
                val dateFmt = "${ds.substring(0, 4)}-${ds.substring(4, 6)}-${ds.substring(6, 8)}"
                val evs = data.optJSONArray("events") ?: continue
                for (i in 0 until evs.length()) {
                    val ev = evs.getJSONObject(i)
                    val comp = ev.optJSONArray("competitions")?.optJSONObject(0) ?: continue
                    if (comp.optJSONObject("status")?.optJSONObject("type")?.optBoolean("completed", false) != true) continue
                    val comps = comp.optJSONArray("competitors") ?: continue
                    if (comps.length() < 2) continue
                    val c0 = comps.getJSONObject(0)
                    val c1 = comps.getJSONObject(1)
                    val home = if (c0.optString("homeAway") == "home") c0 else if (c1.optString("homeAway") == "home") c1 else c0
                    val away = if (home === c0) c1 else c0

                    val hEn = home.optJSONObject("team")?.optString("displayName").orEmpty()
                    val aEn = away.optJSONObject("team")?.optString("displayName").orEmpty()
                    val (hCn, hCol) = SportsTranslations.translateNbaTeam(hEn)
                    val (aCn, aCol) = SportsTranslations.translateNbaTeam(aEn)
                    val hScore = home.optString("score").toIntOrNull() ?: 0
                    val aScore = away.optString("score").toIntOrNull() ?: 0

                    var gameMvp: JSONObject? = null
                    var bestPts = -1.0
                    for ((side, tCn, tCol, oppCn) in listOf(
                        listOf(home, hCn, hCol, aCn),
                        listOf(away, aCn, aCol, hCn),
                    )) {
                        val sObj = side as JSONObject
                        val leaders = sObj.optJSONArray("leaders") ?: continue
                        var ptsPair: Pair<String, String>? = null
                        var rebPair: Pair<String, String>? = null
                        var astPair: Pair<String, String>? = null
                        for (j in 0 until leaders.length()) {
                            val ldr = leaders.getJSONObject(j)
                            val cat = (ldr.optString("shortDisplayName").ifBlank { ldr.optString("name") }).lowercase()
                            val top = ldr.optJSONArray("leaders")?.optJSONObject(0) ?: continue
                            val ath = top.optJSONObject("athlete") ?: JSONObject()
                            val pname = ath.optString("displayName").ifBlank { ath.optString("shortName") }
                            val valStr = top.optString("displayValue")
                            if (pname.isEmpty()) continue
                            when {
                                "pts" in cat || "point" in cat -> ptsPair = pname to valStr
                                "reb" in cat -> rebPair = pname to valStr
                                "ast" in cat || "assist" in cat -> astPair = pname to valStr
                            }
                        }
                        if (ptsPair != null) {
                            val pName = ptsPair.first
                            val pPts = ptsPair.second.toDoubleOrNull() ?: 0.0
                            val rebStr = if (rebPair?.first == pName) rebPair.second else ""
                            val astStr = if (astPair?.first == pName) astPair.second else ""
                            val perf = JSONObject().apply {
                                put("player", pName)
                                put("team_cn", tCn as String)
                                put("team_color", tCol as String)
                                put("opponent_cn", oppCn as String)
                                put("points", pPts.toInt())
                                put("rebounds", rebStr)
                                put("assists", astStr)
                                put("date", dateFmt)
                                put("match_score", "$aCn $aScore-$hScore $hCn")
                            }
                            stars.add(perf)
                            if (pPts > bestPts) {
                                bestPts = pPts
                                gameMvp = perf
                            }
                        }
                    }

                    games.add(
                        JSONObject().apply {
                            put("id", ev.optString("id").ifBlank { "$ds-$aEn-$hEn" })
                            put("date", dateFmt)
                            put("away_cn", aCn)
                            put("away_en", aEn)
                            put("away_color", aCol)
                            put("away_score", aScore)
                            put("home_cn", hCn)
                            put("home_en", hEn)
                            put("home_color", hCol)
                            put("home_score", hScore)
                            put("winner", if (hScore >= aScore) "home" else "away")
                            put("mvp", gameMvp ?: JSONObject.NULL)
                        }
                    )
                }
            }

            games.sortWith(compareByDescending<JSONObject> { it.optString("date") }.thenByDescending { it.optInt("home_score") + it.optInt("away_score") })
            stars.sortWith(compareByDescending<JSONObject> { it.optInt("points") }.thenByDescending { it.optString("date") })
            val seenP = HashSet<String>()
            val topPlayers = stars.filter { seenP.add(it.optString("player")) }.take(20)

            val lines = JSONArray()
            for (g in games.take(5)) {
                val mvp = g.optJSONObject("mvp")
                val mvpTxt = if (mvp != null) "，${mvp.optString("player")}砍下${mvp.optInt("points")}分" else ""
                val d = g.optString("date").drop(5)
                if (g.optInt("home_score") >= g.optInt("away_score")) {
                    lines.put("NBA常规赛（$d）：${g.optString("home_cn")} ${g.optInt("home_score")}-${g.optInt("away_score")} 力克${g.optString("away_cn")}$mvpTxt。")
                } else {
                    lines.put("NBA常规赛（$d）：${g.optString("away_cn")}客场 ${g.optInt("away_score")}-${g.optInt("home_score")} 击败${g.optString("home_cn")}$mvpTxt。")
                }
            }

            val ms = (System.nanoTime() - t0) / 1_000_000
            val latestDate = games.firstOrNull()?.optString("date").orEmpty()
            val active = games.isNotEmpty()
            return JSONObject().apply {
                put("active_this_week", active)
                put("latest_event_date", latestDate)
                put("games", JSONArray(games.take(24)))
                put("top_players", JSONArray(topPlayers))
                put("broadcast_lines", lines)
            } to JSONObject().apply {
                put("sport", "NBA")
                put("ok", true)
                put("active_this_week", active)
                put("latest_event_date", latestDate)
                put("elapsed_ms", ms)
                put("detail", "近${days}天 ${games.size}场赛果 · ${topPlayers.size}位焦点球员")
                put("error", "")
            }
        } catch (e: Throwable) {
            val ms = (System.nanoTime() - t0) / 1_000_000
            return JSONObject().apply {
                put("active_this_week", false); put("latest_event_date", "")
                put("games", JSONArray()); put("top_players", JSONArray()); put("broadcast_lines", JSONArray())
            } to JSONObject().apply {
                put("sport", "NBA"); put("ok", false); put("active_this_week", false)
                put("latest_event_date", ""); put("elapsed_ms", ms); put("detail", "")
                put("error", "${e.javaClass.simpleName}: ${e.message}")
            }
        } finally {
            pool.shutdownNow()
        }
    }

    private fun extractScorers(comp: JSONObject): JSONArray {
        val scorers = JSONArray()
        val details = comp.optJSONArray("details") ?: return scorers
        for (i in 0 until details.length()) {
            if (scorers.length() >= 4) break
            val d = details.getJSONObject(i)
            if (!d.optBoolean("scoringPlay", false)) continue
            val clk = d.optJSONObject("clock")?.optString("displayValue").orEmpty()
            val aths = d.optJSONArray("athletesInvolved")
            val pname = aths?.optJSONObject(0)?.optJSONObject("athlete")?.optString("displayName").orEmpty()
            if (pname.isNotEmpty()) scorers.put("$pname $clk".trim())
        }
        return scorers
    }

    // 3. UCL
    private fun fetchUcl(days: Int, proxyUrl: String): Pair<JSONObject, JSONObject> {
        val t0 = System.nanoTime()
        val now = ZonedDateTime.now(LOCAL_ZONE)
        val candDates = mutableListOf<String>()
        for (i in 0 until 42) {
            val dt = now.minusDays(i.toLong())
            val dow = dt.dayOfWeek.value // 2=Tue, 3=Wed, 4=Thu, 6=Sat (Final)
            if (dow in 2..4 || dow == 6) candDates.add(dt.format(COMPACT_FMT))
        }
        val pool = Executors.newFixedThreadPool(8)
        try {
            val tasks = candDates.take(16).map { ds ->
                Callable {
                    try {
                        ds to httpGetJson("https://site.api.espn.com/apis/site/v2/sports/soccer/uefa.champions/scoreboard?dates=$ds", proxyUrl)
                    } catch (_: Throwable) {
                        ds to null
                    }
                }
            }
            val byDate = HashMap<String, MutableList<JSONObject>>()
            for (f in pool.invokeAll(tasks)) {
                val (ds, data) = f.get()
                if (data == null) continue
                val evs = data.optJSONArray("events") ?: continue
                if (evs.length() == 0) continue
                val dateFmt = "${ds.substring(0, 4)}-${ds.substring(4, 6)}-${ds.substring(6, 8)}"
                val dayList = mutableListOf<JSONObject>()
                for (i in 0 until evs.length()) {
                    val ev = evs.getJSONObject(i)
                    val comp = ev.optJSONArray("competitions")?.optJSONObject(0) ?: continue
                    if (comp.optJSONObject("status")?.optJSONObject("type")?.optBoolean("completed", false) != true) continue
                    val comps = comp.optJSONArray("competitors") ?: continue
                    if (comps.length() < 2) continue
                    val c0 = comps.getJSONObject(0); val c1 = comps.getJSONObject(1)
                    val home = if (c0.optString("homeAway") == "home") c0 else if (c1.optString("homeAway") == "home") c1 else c0
                    val away = if (home === c0) c1 else c0
                    val hEn = home.optJSONObject("team")?.optString("displayName").orEmpty()
                    val aEn = away.optJSONObject("team")?.optString("displayName").orEmpty()
                    val (hCn, hCol) = SportsTranslations.translateUclClub(hEn)
                    val (aCn, aCol) = SportsTranslations.translateUclClub(aEn)
                    dayList.add(
                        JSONObject().apply {
                            put("id", ev.optString("id").ifBlank { "$ds-$hEn-$aEn" })
                            put("date", dateFmt)
                            put("home_cn", hCn); put("home_en", hEn); put("home_color", hCol); put("home_score", home.optString("score").toIntOrNull() ?: 0)
                            put("away_cn", aCn); put("away_en", aEn); put("away_color", aCol); put("away_score", away.optString("score").toIntOrNull() ?: 0)
                            put("scorers", extractScorers(comp))
                        }
                    )
                }
                if (dayList.isNotEmpty()) byDate[dateFmt] = dayList
            }

            val sortedDates = byDate.keys.sortedDescending()
            val latestDay = sortedDates.firstOrNull().orEmpty()
            val matches = mutableListOf<JSONObject>()
            for (d in sortedDates.take(2)) matches.addAll(byDate[d].orEmpty())
            matches.sortWith(compareByDescending<JSONObject> { it.optString("date") }.thenByDescending { it.optInt("home_score") + it.optInt("away_score") })

            val lines = JSONArray()
            for (m in matches.take(5)) {
                val sc = m.optJSONArray("scorers")
                val scTxt = if (sc != null && sc.length() > 0) {
                    "（进球：${(0 until minOf(2, sc.length())).joinToString("、") { sc.optString(it) }}）"
                } else ""
                lines.put("欧冠（${m.optString("date").drop(5)}）：${m.optString("home_cn")} ${m.optInt("home_score")}-${m.optInt("away_score")} ${m.optString("away_cn")}$scTxt。")
            }
            val active = isWithinDays(latestDay, days, now)
            val ms = (System.nanoTime() - t0) / 1_000_000
            val detail = if (active) "近${days}天比赛日 $latestDay · ${matches.size}场赛果" else "本周无赛（最近比赛日 ${latestDay.ifBlank { "-" }}）"
            return JSONObject().apply {
                put("active_this_week", active)
                put("latest_event_date", latestDay)
                put("latest_matchday", latestDay)
                put("matches", JSONArray(matches.take(18)))
                put("broadcast_lines", if (active) lines else JSONArray())
            } to JSONObject().apply {
                put("sport", "欧冠"); put("ok", true); put("active_this_week", active)
                put("latest_event_date", latestDay); put("elapsed_ms", ms); put("detail", detail); put("error", "")
            }
        } catch (e: Throwable) {
            val ms = (System.nanoTime() - t0) / 1_000_000
            return JSONObject().apply {
                put("active_this_week", false); put("latest_event_date", ""); put("latest_matchday", "")
                put("matches", JSONArray()); put("broadcast_lines", JSONArray())
            } to JSONObject().apply {
                put("sport", "欧冠"); put("ok", false); put("active_this_week", false)
                put("latest_event_date", ""); put("elapsed_ms", ms); put("detail", ""); put("error", "${e.javaClass.simpleName}: ${e.message}")
            }
        } finally {
            pool.shutdownNow()
        }
    }

    // 4. LoL
    private fun fetchLol(days: Int, proxyUrl: String): Pair<JSONObject, JSONObject> {
        val t0 = System.nanoTime()
        val now = ZonedDateTime.now(LOCAL_ZONE)
        val hdrs = mapOf("x-api-key" to LOL_API_KEY)
        val pool = Executors.newFixedThreadPool(2)
        try {
            val fSched = pool.submit(Callable { httpGetJson("https://esports-api.lolesports.com/persisted/gw/getSchedule?hl=zh-CN", proxyUrl, hdrs) })
            val fTeams = pool.submit(Callable { httpGetJson("https://esports-api.lolesports.com/persisted/gw/getTeams?hl=zh-CN", proxyUrl, hdrs) })
            val schedJson = fSched.get()
            val teamsJson = fTeams.get()

            val rawEvs = schedJson.optJSONObject("data")?.optJSONObject("schedule")?.optJSONArray("events") ?: JSONArray()
            val matches = mutableListOf<JSONObject>()
            for (i in 0 until rawEvs.length()) {
                val ev = rawEvs.getJSONObject(i)
                if (ev.optString("state") != "completed") continue
                val tms = ev.optJSONObject("match")?.optJSONArray("teams") ?: continue
                if (tms.length() < 2) continue
                val t1 = tms.getJSONObject(0); val t2 = tms.getJSONObject(1)
                val c1 = t1.optString("code").ifBlank { t1.optString("name").take(4) }
                val c2 = t2.optString("code").ifBlank { t2.optString("name").take(4) }
                val w1 = t1.optJSONObject("result")?.optInt("gameWins", 0) ?: 0
                val w2 = t2.optJSONObject("result")?.optInt("gameWins", 0) ?: 0
                val startIso = ev.optString("startTime")
                val dateStr = if (startIso.length >= 10) startIso.take(10) else ""
                matches.add(
                    JSONObject().apply {
                        put("date", dateStr)
                        put("league", ev.optJSONObject("league")?.optString("name").orEmpty().ifBlank { "LoL" })
                        put("team1_name", t1.optString("name").ifBlank { c1 })
                        put("team1_code", c1)
                        put("team1_color", SportsTranslations.LOL_TEAM_COLORS[c1] ?: "#38BDF8")
                        put("team1_score", w1)
                        put("team2_name", t2.optString("name").ifBlank { c2 })
                        put("team2_code", c2)
                        put("team2_color", SportsTranslations.LOL_TEAM_COLORS[c2] ?: "#F59E0B")
                        put("team2_score", w2)
                        put("winner", if (w1 >= w2) "team1" else "team2")
                    }
                )
            }
            matches.sortByDescending { it.optString("date") }

            val roleOrder = mapOf("top" to 0, "jungle" to 1, "mid" to 2, "bottom" to 3, "support" to 4)
            val priorityCodes = listOf("BLG", "TES", "AL", "JDG", "WBG", "IG", "T1", "GEN", "HLE", "DK", "KT", "LNG")
            val rosters = mutableListOf<JSONObject>()
            val rawTeams = teamsJson.optJSONObject("data")?.optJSONArray("teams") ?: JSONArray()
            for (i in 0 until rawTeams.length()) {
                val t = rawTeams.getJSONObject(i)
                val league = t.optJSONObject("homeLeague")?.optString("name").orEmpty()
                val players = t.optJSONArray("players") ?: continue
                if ((league != "LPL" && league != "LCK") || players.length() < 5) continue
                val code = t.optString("code")
                val pList = List(players.length()) { players.getJSONObject(it) }
                    .sortedBy { roleOrder[it.optString("role").lowercase()] ?: 9 }
                val seenR = HashSet<String>()
                val lineup = JSONArray()
                for (p in pList) {
                    val rk = p.optString("role").lowercase()
                    if (rk in roleOrder && seenR.add(rk)) {
                        lineup.put(JSONObject().apply {
                            put("role_cn", SportsTranslations.translateLolRole(rk))
                            put("role_en", rk)
                            put("id", p.optString("summonerName"))
                        })
                    }
                }
                if (lineup.length() < 5) continue
                val pri = priorityCodes.indexOf(code).let { if (it >= 0) it else 99 }
                rosters.add(
                    JSONObject().apply {
                        put("priority", pri)
                        put("league", league)
                        put("code", code)
                        put("name", t.optString("name").ifBlank { code })
                        put("color", SportsTranslations.LOL_TEAM_COLORS[code] ?: if (league == "LCK") "#C89B3C" else "#E11D48")
                        put("players", lineup)
                    }
                )
            }
            rosters.sortWith(compareBy<JSONObject>({ it.optInt("priority") }, { it.optString("league") }, { it.optString("name") }))

            val weekMatches = matches.filter { isWithinDays(it.optString("date"), days, now) }
            val active = weekMatches.isNotEmpty()
            val lines = JSONArray()
            for (m in (if (active) weekMatches else matches).take(4)) {
                val d = m.optString("date").drop(5)
                if (m.optInt("team1_score") >= m.optInt("team2_score")) {
                    lines.put("英雄联盟 ${m.optString("league")}（$d）：${m.optString("team1_code")} ${m.optInt("team1_score")}-${m.optInt("team2_score")} 战胜 ${m.optString("team2_code")}。")
                } else {
                    lines.put("英雄联盟 ${m.optString("league")}（$d）：${m.optString("team2_code")} ${m.optInt("team2_score")}-${m.optInt("team1_score")} 战胜 ${m.optString("team1_code")}。")
                }
            }
            val latestDate = matches.firstOrNull()?.optString("date").orEmpty()
            val ms = (System.nanoTime() - t0) / 1_000_000
            val detail = if (active) "近${days}天 ${weekMatches.size}场赛果 · ${rosters.size}支LPL/LCK战队" else "本周休赛（最近比赛 ${latestDate.ifBlank { "-" }}）· ${rosters.size}支战队"
            return JSONObject().apply {
                put("active_this_week", active)
                put("latest_event_date", latestDate)
                put("matches", JSONArray((if (active) weekMatches else matches).take(20)))
                put("rosters", JSONArray(rosters.take(16)))
                put("broadcast_lines", if (active) lines else JSONArray())
            } to JSONObject().apply {
                put("sport", "英雄联盟"); put("ok", true); put("active_this_week", active)
                put("latest_event_date", latestDate); put("elapsed_ms", ms); put("detail", detail); put("error", "")
            }
        } catch (e: Throwable) {
            val ms = (System.nanoTime() - t0) / 1_000_000
            return JSONObject().apply {
                put("active_this_week", false); put("latest_event_date", "")
                put("matches", JSONArray()); put("rosters", JSONArray()); put("broadcast_lines", JSONArray())
            } to JSONObject().apply {
                put("sport", "英雄联盟"); put("ok", false); put("active_this_week", false)
                put("latest_event_date", ""); put("elapsed_ms", ms); put("detail", ""); put("error", "${e.javaClass.simpleName}: ${e.message}")
            }
        } finally {
            pool.shutdownNow()
        }
    }

    // 5. EPL
    private fun fetchEpl(days: Int, proxyUrl: String): Pair<JSONObject, JSONObject> {
        val t0 = System.nanoTime()
        val now = ZonedDateTime.now(LOCAL_ZONE)
        val count = days.coerceIn(1, 14)
        val dateStrs = List(count) { now.minusDays(it.toLong()).format(COMPACT_FMT) }
        val pool = Executors.newFixedThreadPool(8)
        try {
            val fSt = pool.submit(Callable { httpGetJson("https://site.api.espn.com/apis/v2/sports/soccer/eng.1/standings", proxyUrl) })
            val dayFuts = dateStrs.map { ds ->
                ds to pool.submit(Callable {
                    try {
                        httpGetJson("https://site.api.espn.com/apis/site/v2/sports/soccer/eng.1/scoreboard?dates=$ds", proxyUrl)
                    } catch (_: Throwable) { null }
                })
            }

            val stJson = fSt.get()
            val standings = mutableListOf<JSONObject>()
            var seasonName = "Premier League"
            val children = stJson.optJSONArray("children")
            if (children != null && children.length() > 0) {
                val c0 = children.getJSONObject(0)
                seasonName = c0.optString("name").ifBlank { "Premier League" }
                val entries = c0.optJSONObject("standings")?.optJSONArray("entries") ?: JSONArray()
                for (i in 0 until entries.length()) {
                    val en = entries.getJSONObject(i)
                    val tEn = en.optJSONObject("team")?.optString("displayName").orEmpty()
                    val (tCn, tCol) = SportsTranslations.translateUclClub(tEn)
                    val smap = HashMap<String, String>()
                    val stats = en.optJSONArray("stats") ?: JSONArray()
                    for (j in 0 until stats.length()) {
                        val s = stats.getJSONObject(j)
                        smap[s.optString("name")] = s.optString("displayValue")
                    }
                    standings.add(
                        JSONObject().apply {
                            put("position", smap["rank"]?.toIntOrNull() ?: 0)
                            put("team_cn", tCn); put("team_en", tEn); put("team_color", tCol)
                            put("played", smap["gamesPlayed"] ?: "0")
                            put("record", smap["overall"] ?: "")
                            put("gd", smap["pointDifferential"] ?: "0")
                            put("points", smap["points"]?.toDoubleOrNull()?.toInt() ?: 0)
                        }
                    )
                }
                standings.sortBy { it.optInt("position") }
            }

            val matches = mutableListOf<JSONObject>()
            val seenIds = HashSet<String>()
            for ((ds, fut) in dayFuts) {
                val data = fut.get() ?: continue
                val dateFmt = "${ds.substring(0, 4)}-${ds.substring(4, 6)}-${ds.substring(6, 8)}"
                val evs = data.optJSONArray("events") ?: continue
                for (i in 0 until evs.length()) {
                    val ev = evs.getJSONObject(i)
                    val evId = ev.optString("id")
                    if (!seenIds.add(evId)) continue
                    val comp = ev.optJSONArray("competitions")?.optJSONObject(0) ?: continue
                    if (comp.optJSONObject("status")?.optJSONObject("type")?.optBoolean("completed", false) != true) continue
                    val comps = comp.optJSONArray("competitors") ?: continue
                    if (comps.length() < 2) continue
                    val c0 = comps.getJSONObject(0); val c1 = comps.getJSONObject(1)
                    val home = if (c0.optString("homeAway") == "home") c0 else if (c1.optString("homeAway") == "home") c1 else c0
                    val away = if (home === c0) c1 else c0
                    val (hCn, hCol) = SportsTranslations.translateUclClub(home.optJSONObject("team")?.optString("displayName").orEmpty())
                    val (aCn, aCol) = SportsTranslations.translateUclClub(away.optJSONObject("team")?.optString("displayName").orEmpty())
                    matches.add(
                        JSONObject().apply {
                            put("id", evId); put("date", dateFmt)
                            put("home_cn", hCn); put("home_color", hCol); put("home_score", home.optString("score").toIntOrNull() ?: 0)
                            put("away_cn", aCn); put("away_color", aCol); put("away_score", away.optString("score").toIntOrNull() ?: 0)
                            put("scorers", extractScorers(comp))
                        }
                    )
                }
            }
            matches.sortWith(compareByDescending<JSONObject> { it.optString("date") }.thenByDescending { it.optInt("home_score") + it.optInt("away_score") })

            val lines = JSONArray()
            if (standings.isNotEmpty()) {
                val t3 = standings.take(3).joinToString("、") { "${it.optString("team_cn")}（${it.optInt("points")}分）" }
                lines.put("英超积分榜前三：${t3}。")
            }
            for (m in matches.take(4)) {
                val sc = m.optJSONArray("scorers")
                val scTxt = if (sc != null && sc.length() > 0) "（进球：${(0 until minOf(2, sc.length())).joinToString("、") { sc.optString(it) }}）" else ""
                lines.put("英超（${m.optString("date").drop(5)}）：${m.optString("home_cn")} ${m.optInt("home_score")}-${m.optInt("away_score")} ${m.optString("away_cn")}$scTxt。")
            }
            val latestDate = matches.firstOrNull()?.optString("date").orEmpty()
            val active = matches.isNotEmpty()
            val ms = (System.nanoTime() - t0) / 1_000_000
            return JSONObject().apply {
                put("season", seasonName); put("active_this_week", active); put("latest_event_date", latestDate)
                put("standings", JSONArray(standings.take(20))); put("matches", JSONArray(matches.take(16)))
                put("broadcast_lines", if (active) lines else JSONArray())
            } to JSONObject().apply {
                put("sport", "英超"); put("ok", true); put("active_this_week", active)
                put("latest_event_date", latestDate); put("elapsed_ms", ms)
                put("detail", "近${days}天 ${matches.size}场赛果 · ${standings.size}队积分榜"); put("error", "")
            }
        } catch (e: Throwable) {
            val ms = (System.nanoTime() - t0) / 1_000_000
            return JSONObject().apply {
                put("season", ""); put("active_this_week", false); put("latest_event_date", "")
                put("standings", JSONArray()); put("matches", JSONArray()); put("broadcast_lines", JSONArray())
            } to JSONObject().apply {
                put("sport", "英超"); put("ok", false); put("active_this_week", false)
                put("latest_event_date", ""); put("elapsed_ms", ms); put("detail", ""); put("error", "${e.javaClass.simpleName}: ${e.message}")
            }
        } finally {
            pool.shutdownNow()
        }
    }

    private fun vlrEtaWithinDays(eta: String, days: Int): Boolean {
        val s = eta.lowercase().trim()
        if (s.isEmpty() || "mo" in s || "y" in s) return false
        if (!Regex("\\d+\\s*(?:w|d|h|m|s)").containsMatchIn(s)) return false
        val w = Regex("(\\d+)\\s*w").find(s)?.groupValues?.get(1)?.toIntOrNull() ?: 0
        val d = Regex("(\\d+)\\s*d").find(s)?.groupValues?.get(1)?.toIntOrNull() ?: 0
        return w * 7 + d <= days
    }

    // 6. VALORANT / VCT
    private fun fetchValorant(days: Int, proxyUrl: String): Pair<JSONObject, JSONObject> {
        val t0 = System.nanoTime()
        val pool = Executors.newFixedThreadPool(2)
        try {
            val fRank = pool.submit(Callable { httpGetText("https://www.vlr.gg/rankings/china", proxyUrl) })
            val fRes = pool.submit(Callable { httpGetText("https://www.vlr.gg/matches/results", proxyUrl) })
            val rankHtml = fRank.get()
            val resHtml = fRes.get()

            val rankings = mutableListOf<JSONObject>()
            val rankParts = rankHtml.split("<div class=\"rank-item wf-card fc-flex\">").drop(1)
            for (blk in rankParts) {
                val pos = Regex("class=\"rank-item-rank-num\"[^>]*>\\s*(\\d+)\\s*<").find(blk)?.groupValues?.get(1)?.toIntOrNull() ?: continue
                val teamRaw = Regex("<img[^>]+alt=\"([^\"]+)\"").find(blk)?.groupValues?.get(1) ?: continue
                val rating = Regex("class=\"rank-item-rating\"[^>]*>\\s*(\\d+)\\s*<").find(blk)?.groupValues?.get(1)?.toIntOrNull() ?: continue
                val tEn = unescapeHtml(teamRaw).trim()
                val (tCn, tCol) = SportsTranslations.translateVctTeam(tEn)
                rankings.add(JSONObject().apply {
                    put("position", pos); put("team_cn", tCn); put("team_en", tEn); put("team_color", tCol); put("rating", rating)
                })
                if (rankings.size >= 15) break
            }

            val matches = mutableListOf<JSONObject>()
            val matchRe = Regex("<a href=\"/\\d+/[^\"]+\" class=\"wf-module-item match-item[\\s\\S]*?</a>")
            for (m in matchRe.findAll(resHtml).take(24)) {
                val blk = m.value
                val tNames = Regex("class=\"text-of\"[^>]*>([\\s\\S]*?)</div>").findAll(blk)
                    .map { unescapeHtml(it.groupValues[1].replace(Regex("<[^>]+>"), "")).replace(Regex("\\s+"), " ").trim() }.toList()
                val tScores = Regex("class=\"match-item-vs-team-score[^\"]*\"[^>]*>([\\s\\S]*?)</div>").findAll(blk)
                    .map { it.groupValues[1].trim() }.toList()
                val evRaw = Regex("class=\"match-item-event[^\"]*\"[^>]*>([\\s\\S]*?)</div>").find(blk)?.groupValues?.get(1)
                val eventName = if (evRaw != null) unescapeHtml(evRaw.replace(Regex("<[^>]+>"), " ")).replace(Regex("\\s+"), " ").trim() else "VCT"
                if (tNames.size < 2 || tScores.size < 2) continue
                val s1 = tScores[0].toIntOrNull() ?: continue
                val s2 = tScores[1].toIntOrNull() ?: continue
                val (n1, c1) = SportsTranslations.translateVctTeam(tNames[0])
                val (n2, c2) = SportsTranslations.translateVctTeam(tNames[1])
                val etaRaw = Regex("class=\"ml-eta[^\"]*\"[^>]*>([\\s\\S]*?)</div>").find(blk)?.groupValues?.get(1).orEmpty()
                val eta = unescapeHtml(etaRaw).replace(Regex("\\s+"), " ").trim()
                val inWeek = vlrEtaWithinDays(eta, days)
                matches.add(JSONObject().apply {
                    put("event", eventName.take(38)); put("eta", eta); put("within_week", inWeek)
                    put("team1_name", n1); put("team1_color", c1); put("team1_score", s1)
                    put("team2_name", n2); put("team2_color", c2); put("team2_score", s2)
                    put("winner", if (s1 >= s2) "team1" else "team2")
                })
                if (matches.size >= 16) break
            }

            val weekMatches = matches.filter { it.optBoolean("within_week") }
            val active = weekMatches.isNotEmpty()
            val lines = JSONArray()
            if (rankings.isNotEmpty() && active) {
                val t3 = rankings.take(3).joinToString("、") { "${it.optString("team_cn")}（${it.optInt("rating")}分）" }
                lines.put("无畏契约 CN 赛区战队实力榜前三：${t3}。")
            }
            for (m in (if (active) weekMatches else matches).take(3)) {
                if (m.optInt("team1_score") >= m.optInt("team2_score")) {
                    lines.put("无畏契约（${m.optString("event")}）：${m.optString("team1_name")} ${m.optInt("team1_score")}-${m.optInt("team2_score")} 战胜 ${m.optString("team2_name")}。")
                } else {
                    lines.put("无畏契约（${m.optString("event")}）：${m.optString("team2_name")} ${m.optInt("team2_score")}-${m.optInt("team1_score")} 战胜 ${m.optString("team1_name")}。")
                }
            }
            val ms = (System.nanoTime() - t0) / 1_000_000
            val detail = if (active) "近${days}天 ${weekMatches.size}场赛果 · CN赛区 ${rankings.size}支战队" else "本周无大赛（CN赛区 ${rankings.size}支战队榜）"
            val latest = weekMatches.firstOrNull()?.optString("eta") ?: matches.firstOrNull()?.optString("eta").orEmpty()
            return JSONObject().apply {
                put("active_this_week", active); put("latest_event_date", latest)
                put("rankings", JSONArray(rankings))
                put("matches", JSONArray(if (active) weekMatches else matches))
                put("broadcast_lines", if (active) lines else JSONArray())
            } to JSONObject().apply {
                put("sport", "无畏契约"); put("ok", true); put("active_this_week", active)
                put("latest_event_date", if (active) latest else ""); put("elapsed_ms", ms); put("detail", detail); put("error", "")
            }
        } catch (e: Throwable) {
            val ms = (System.nanoTime() - t0) / 1_000_000
            return JSONObject().apply {
                put("active_this_week", false); put("latest_event_date", "")
                put("rankings", JSONArray()); put("matches", JSONArray()); put("broadcast_lines", JSONArray())
            } to JSONObject().apply {
                put("sport", "无畏契约"); put("ok", false); put("active_this_week", false)
                put("latest_event_date", ""); put("elapsed_ms", ms); put("detail", ""); put("error", "${e.javaClass.simpleName}: ${e.message}")
            }
        } finally {
            pool.shutdownNow()
        }
    }

    // 7. Reserved Olympics
    private fun fetchOlympics(days: Int): Pair<JSONObject, JSONObject> {
        val now = ZonedDateTime.now(LOCAL_ZONE).toLocalDate()
        val games = listOf(
            listOf("2028 洛杉矶夏季奥运会", "2028-07-14", "2028-07-30", "夏奥会", "美国·洛杉矶"),
            listOf("2030 法国阿尔卑斯冬奥会", "2030-02-01", "2030-02-17", "冬奥会", "法国·阿尔卑斯"),
            listOf("2032 布里斯班夏季奥运会", "2032-07-23", "2032-08-08", "夏奥会", "澳大利亚·布里斯班"),
        )
        var chosen = games[0]
        var active = false
        var daysUntil = 0L
        for (g in games) {
            val s = LocalDate.parse(g[1], DATE_FMT)
            val e = LocalDate.parse(g[2], DATE_FMT)
            if (!now.isBefore(s.minusDays(2)) && !now.isAfter(e.plusDays(days.toLong()))) {
                chosen = g; active = true; daysUntil = maxOf(0L, ChronoUnit.DAYS.between(now, s)); break
            }
            if (s.isAfter(now)) {
                chosen = g; daysUntil = ChronoUnit.DAYS.between(now, s); break
            }
        }
        val upArr = JSONArray().apply {
            games.forEach { put(JSONObject().put("name", it[0]).put("start_date", it[1]).put("kind", it[3]).put("host", it[4])) }
        }
        return JSONObject().apply {
            put("reserved", true); put("active_this_week", active)
            put("next_event", JSONObject().apply {
                put("name", chosen[0]); put("start_date", chosen[1]); put("end_date", chosen[2])
                put("kind", chosen[3]); put("host", chosen[4]); put("days_until", daysUntil)
            })
            put("upcoming_list", upArr); put("medals", JSONArray()); put("broadcast_lines", JSONArray())
        } to JSONObject().apply {
            put("sport", "奥运会/冬奥"); put("ok", true); put("active_this_week", active); put("reserved", true)
            put("elapsed_ms", 1); put("detail", "专题预留 · 距${chosen[0]}还有 $daysUntil 天"); put("error", "")
        }
    }

    // 8. Reserved World Cup
    private fun fetchWorldCup(days: Int, proxyUrl: String): Pair<JSONObject, JSONObject> {
        val t0 = System.nanoTime()
        val now = ZonedDateTime.now(LOCAL_ZONE)
        val matches = mutableListOf<JSONObject>()
        val pool = Executors.newFixedThreadPool(4)
        try {
            val dateStrs = List(days.coerceIn(1, 7)) { now.minusDays(it.toLong()).format(COMPACT_FMT) }
            val futs = dateStrs.map { ds ->
                ds to pool.submit(Callable {
                    try { httpGetJson("https://site.api.espn.com/apis/site/v2/sports/soccer/fifa.world/scoreboard?dates=$ds", proxyUrl) }
                    catch (_: Throwable) { null }
                })
            }
            for ((ds, fut) in futs) {
                val data = fut.get() ?: continue
                val dateFmt = "${ds.substring(0, 4)}-${ds.substring(4, 6)}-${ds.substring(6, 8)}"
                val evs = data.optJSONArray("events") ?: continue
                for (i in 0 until evs.length()) {
                    val comp = evs.getJSONObject(i).optJSONArray("competitions")?.optJSONObject(0) ?: continue
                    if (comp.optJSONObject("status")?.optJSONObject("type")?.optBoolean("completed", false) != true) continue
                    val comps = comp.optJSONArray("competitors") ?: continue
                    if (comps.length() < 2) continue
                    val c0 = comps.getJSONObject(0); val c1 = comps.getJSONObject(1)
                    val home = if (c0.optString("homeAway") == "home") c0 else c1
                    val away = if (home === c0) c1 else c0
                    val (hCn, hCol) = SportsTranslations.translateUclClub(home.optJSONObject("team")?.optString("displayName").orEmpty())
                    val (aCn, aCol) = SportsTranslations.translateUclClub(away.optJSONObject("team")?.optString("displayName").orEmpty())
                    matches.add(JSONObject().apply {
                        put("date", dateFmt)
                        put("home_cn", hCn); put("home_color", hCol); put("home_score", home.optString("score").toIntOrNull() ?: 0)
                        put("away_cn", aCn); put("away_color", aCol); put("away_score", away.optString("score").toIntOrNull() ?: 0)
                        put("scorers", extractScorers(comp))
                    })
                }
            }
        } catch (_: Throwable) {} finally { pool.shutdownNow() }

        matches.sortByDescending { it.optString("date") }
        val active = matches.isNotEmpty()
        val daysUntil = maxOf(0L, ChronoUnit.DAYS.between(now.toLocalDate(), LocalDate.of(2030, 6, 8)))
        val lines = JSONArray().apply {
            matches.take(4).forEach {
                put("世界杯（${it.optString("date").drop(5)}）：${it.optString("home_cn")} ${it.optInt("home_score")}-${it.optInt("away_score")} ${it.optString("away_cn")}。")
            }
        }
        val ms = (System.nanoTime() - t0) / 1_000_000
        return JSONObject().apply {
            put("reserved", true); put("active_this_week", active)
            put("next_event", JSONObject().apply {
                put("name", "2030 国际足联世界杯"); put("start_date", "2030-06-08")
                put("host", "西班牙 / 葡萄牙 / 摩洛哥（百年纪念赛）"); put("days_until", daysUntil)
            })
            put("matches", JSONArray(matches.take(12))); put("broadcast_lines", lines)
        } to JSONObject().apply {
            put("sport", "世界杯"); put("ok", true); put("active_this_week", active); put("reserved", true)
            put("elapsed_ms", ms)
            put("detail", if (active) "近${days}天 ${matches.size}场赛果" else "专题预留 · 距2030世界杯还有 $daysUntil 天")
            put("error", "")
        }
    }

    fun fetchAll(days: Int = 7, proxyUrl: String = ""): JSONObject {
        val now = ZonedDateTime.now(LOCAL_ZONE)
        val pool = Executors.newFixedThreadPool(8)
        try {
            val fF1 = pool.submit(Callable { fetchF1(days, proxyUrl) })
            val fNba = pool.submit(Callable { fetchNba(days, proxyUrl) })
            val fUcl = pool.submit(Callable { fetchUcl(days, proxyUrl) })
            val fEpl = pool.submit(Callable { fetchEpl(days, proxyUrl) })
            val fLol = pool.submit(Callable { fetchLol(days, proxyUrl) })
            val fVal = pool.submit(Callable { fetchValorant(days, proxyUrl) })
            val fOly = pool.submit(Callable { fetchOlympics(days) })
            val fWc = pool.submit(Callable { fetchWorldCup(days, proxyUrl) })

            val (f1, f1St) = fF1.get()
            val (nba, nbaSt) = fNba.get()
            val (ucl, uclSt) = fUcl.get()
            val (epl, eplSt) = fEpl.get()
            val (lol, lolSt) = fLol.get()
            val (vl, valSt) = fVal.get()
            val (oly, olySt) = fOly.get()
            val (wc, wcSt) = fWc.get()

            val allLines = JSONArray()
            for (obj in listOf(f1, nba, ucl, epl, lol, vl, wc)) {
                val arr = obj.optJSONArray("broadcast_lines") ?: continue
                for (i in 0 until arr.length()) allLines.put(arr.getString(i))
            }

            return JSONObject().apply {
                put("generated_at", now.format(TS_FMT))
                put("days", days)
                put("statuses", JSONArray(listOf(f1St, nbaSt, uclSt, eplSt, lolSt, valSt, olySt, wcSt)))
                put("f1", f1)
                put("nba", nba)
                put("ucl", ucl)
                put("epl", epl)
                put("lol", lol)
                put("val", vl)
                put("olympics", oly)
                put("worldcup", wc)
                put("broadcast_lines", allLines)
            }
        } finally {
            pool.shutdownNow()
        }
    }
}
