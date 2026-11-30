package chat.caper.android.data

import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import okhttp3.Request

/**
 * The newest build Google Play hands to testers (release.yml's
 * latest-android.json), for "Update available". Public and unauthenticated.
 */
suspend fun CaperApi.newestPhoneBuild(): Long {
    val request = Request.Builder().url("$baseUrl/api/updates/android").build()
    return client.newCall(request).awaitDecoded { response ->
        if (!response.isSuccessful) throw ApiException(response.code, "Update information is unavailable.")
        val source = response.body.source()
        source.request(1025)
        require(source.buffer.size <= 1024)
        val build = json().parseToJsonElement(source.readUtf8()).jsonObject.getValue("build").jsonPrimitive
        require(!build.isString && build.long > 0)
        build.long
    }
}
