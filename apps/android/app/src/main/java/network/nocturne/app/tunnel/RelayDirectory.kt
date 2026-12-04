package network.nocturne.app.tunnel

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONArray
import java.net.HttpURLConnection
import java.net.URL

data class Relay(
    val endpoint: String,
    val identityKey: String,
    val staticKey: String,
    val pricePerMb: Long,
    val capacityMbps: Long,
    val region: String,
)

/**
 * Reads the relay registry from a node. The client pins the keys it gets
 * here, so a relay that swaps its identity mid-session is refused.
 */
object RelayDirectory {
    suspend fun fetch(nodeUrl: String): List<Relay> = withContext(Dispatchers.IO) {
        fetchBlocking(nodeUrl)
    }

    fun fetchBlocking(nodeUrl: String): List<Relay> {
        val url = URL(nodeUrl.trimEnd('/') + "/v1/relays")
        val connection = (url.openConnection() as HttpURLConnection).apply {
            requestMethod = "GET"
            connectTimeout = 8_000
            readTimeout = 8_000
            setRequestProperty("accept", "application/json")
        }
        try {
            val body = connection.inputStream.bufferedReader().use { it.readText() }
            return parse(body)
        } finally {
            connection.disconnect()
        }
    }

    fun parse(body: String): List<Relay> {
        val array = JSONArray(body)
        val relays = ArrayList<Relay>(array.length())
        for (index in 0 until array.length()) {
            val item = array.getJSONObject(index)
            relays.add(
                Relay(
                    endpoint = item.getString("endpoint"),
                    identityKey = item.getString("identity_key"),
                    staticKey = item.getString("static_key"),
                    pricePerMb = item.optLong("price_per_mb", 0),
                    capacityMbps = item.optLong("capacity_mbps", 0),
                    region = item.optString("region", "global"),
                ),
            )
        }
        return relays.sortedBy { it.pricePerMb }
    }
}
