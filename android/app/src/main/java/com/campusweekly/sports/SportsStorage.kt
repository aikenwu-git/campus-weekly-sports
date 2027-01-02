package com.campusweekly.sports

import android.content.Context
import org.json.JSONObject
import java.io.File

class SportsStorage(context: Context) {
    private val dataFile = File(context.filesDir, "sports_data.json")
    private val settingsFile = File(context.filesDir, "settings.json")

    @Synchronized
    fun loadSportsData(): JSONObject? {
        if (!dataFile.exists()) return null
        return try {
            JSONObject(dataFile.readText(Charsets.UTF_8))
        } catch (_: Throwable) {
            null
        }
    }

    @Synchronized
    fun saveSportsData(data: JSONObject) {
        dataFile.parentFile?.mkdirs()
        dataFile.writeText(data.toString(), Charsets.UTF_8)
    }

    @Synchronized
    fun loadSettings(): JSONObject {
        val defaults = JSONObject().apply {
            put("proxy_url", "")
            put("program_title", "校园体育快讯 · SPORTS CENTER")
            put("top_n", 10)
            put("auto_interval", 8)
            put("bg_mode", "broadcast")
            put("export_dir", "相册 / Movies/CampusWeeklySports")
            put("auto_fetch_on_open", true)
        }
        if (!settingsFile.exists()) return defaults
        return try {
            val saved = JSONObject(settingsFile.readText(Charsets.UTF_8))
            val keys = saved.keys()
            while (keys.hasNext()) {
                val k = keys.next()
                defaults.put(k, saved.get(k))
            }
            defaults
        } catch (_: Throwable) {
            defaults
        }
    }

    @Synchronized
    fun saveSettings(settings: JSONObject) {
        settingsFile.parentFile?.mkdirs()
        settingsFile.writeText(settings.toString(2), Charsets.UTF_8)
    }
}
