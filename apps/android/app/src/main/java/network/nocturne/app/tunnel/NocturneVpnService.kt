package network.nocturne.app.tunnel

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Intent
import android.net.VpnService
import android.os.Build
import android.os.ParcelFileDescriptor
import androidx.compose.runtime.mutableStateOf
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import network.nocturne.app.MainActivity
import network.nocturne.app.R
import org.json.JSONObject

/** Live counters the interface reads without touching the service. */
data class TunnelStats(
    val bytesUp: Long = 0,
    val bytesDown: Long = 0,
    val flowsOpened: Long = 0,
    val dnsQueries: Long = 0,
)

/**
 * The `VpnService` body.
 *
 * Android hands us a descriptor carrying raw IP packets. The Rust stack in
 * `nocturne-mobile` terminates TCP, forwards it through the local SOCKS front
 * end, and answers DNS over TCP. Nothing leaves the device in clear text.
 */
class NocturneVpnService : VpnService() {
    companion object {
        const val ACTION_CONNECT = "network.nocturne.app.CONNECT"
        const val ACTION_DISCONNECT = "network.nocturne.app.DISCONNECT"
        const val EXTRA_ENDPOINT = "endpoint"
        const val EXTRA_IDENTITY = "identity"
        const val EXTRA_STATIC = "static"
        const val EXTRA_KILL_SWITCH = "killSwitch"

        const val SOCKS_PORT = 1080
        const val MTU = 1500

        val connected = mutableStateOf(false)
        val stats = mutableStateOf(TunnelStats())
        val lastError = mutableStateOf<String?>(null)
    }

    private var descriptor: ParcelFileDescriptor? = null
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private var poller: Job? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_DISCONNECT -> {
                stopTunnel()
                return START_NOT_STICKY
            }
            else -> connect(intent)
        }
        return START_STICKY
    }

    private fun connect(intent: Intent?) {
        val endpoint = intent?.getStringExtra(EXTRA_ENDPOINT) ?: return
        val identity = intent.getStringExtra(EXTRA_IDENTITY) ?: return
        val staticKey = intent.getStringExtra(EXTRA_STATIC) ?: return
        val killSwitch = intent?.getBooleanExtra(EXTRA_KILL_SWITCH, true) ?: true

        if (connected.value) return
        lastError.value = null

        startForeground(NOTIFICATION_ID, notification())

        if (!TunnelBridge.nativeStart(endpoint, identity, staticKey, SOCKS_PORT)) {
            lastError.value = "The relay front end did not start."
            stopTunnel()
            return
        }

        val builder = Builder()
            .setSession("Nocturne")
            .setMtu(MTU)
            .addAddress("10.10.0.2", 32)
            .addDnsServer("10.10.0.2")
            .addRoute("0.0.0.0", 0)
            .setBlocking(killSwitch)

        // Our own traffic must not re-enter the tunnel.
        try {
            builder.addDisallowedApplication(packageName)
        } catch (_: Exception) {
        }

        val tun = try {
            builder.establish()
        } catch (error: Exception) {
            lastError.value = error.message ?: "Android refused the tunnel."
            null
        }

        if (tun == null) {
            stopTunnel()
            return
        }

        descriptor = tun
        TunnelBridge.nativeStartTun(tun.detachFd(), MTU, SOCKS_PORT)
        connected.value = true
        startPolling()
    }

    private fun startPolling() {
        poller?.cancel()
        poller = scope.launch {
            while (connected.value) {
                runCatching {
                    val json = JSONObject(TunnelBridge.nativeStats())
                    stats.value = TunnelStats(
                        bytesUp = json.optLong("bytesUp"),
                        bytesDown = json.optLong("bytesDown"),
                        flowsOpened = json.optLong("flowsOpened"),
                        dnsQueries = json.optLong("dnsQueries"),
                    )
                }
                delay(1_000)
            }
        }
    }

    fun stopTunnel() {
        connected.value = false
        poller?.cancel()
        poller = null
        runCatching { TunnelBridge.nativeStop() }
        runCatching { descriptor?.close() }
        descriptor = null
        stats.value = TunnelStats()
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onRevoke() {
        stopTunnel()
        super.onRevoke()
    }

    override fun onDestroy() {
        stopTunnel()
        scope.cancel()
        super.onDestroy()
    }

    private fun notification(): Notification {
        val manager = getSystemService(NotificationManager::class.java)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val channel = NotificationChannel(
                CHANNEL_ID,
                getString(R.string.vpn_channel_name),
                NotificationManager.IMPORTANCE_LOW,
            ).apply {
                description = getString(R.string.vpn_channel_description)
                setShowBadge(false)
            }
            manager.createNotificationChannel(channel)
        }

        val open = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_IMMUTABLE,
        )

        return Notification.Builder(this, CHANNEL_ID)
            .setContentTitle(getString(R.string.vpn_notification_title))
            .setContentText("Traffic is sealed and forwarded through a relay.")
            .setSmallIcon(R.drawable.ic_launcher_foreground)
            .setOngoing(true)
            .setContentIntent(open)
            .build()
    }
}

private const val CHANNEL_ID = "nocturne-tunnel"
private const val NOTIFICATION_ID = 41
