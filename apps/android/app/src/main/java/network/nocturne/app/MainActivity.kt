package network.nocturne.app

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.net.VpnService
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.Star
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.ContextCompat
import network.nocturne.app.data.ProfileStore
import network.nocturne.app.tunnel.NocturneVpnService
import network.nocturne.app.tunnel.Relay
import network.nocturne.app.tunnel.RelayDirectory
import network.nocturne.app.tunnel.TunnelBridge
import network.nocturne.app.ui.CryptoScreen
import network.nocturne.app.ui.HomeScreen
import network.nocturne.app.ui.Ink
import network.nocturne.app.ui.NocturneTheme
import network.nocturne.app.ui.Onboarding
import network.nocturne.app.ui.SettingsScreen

private const val RELAY_PORT = 9000
private const val RELAY_PRICE = 1_000

class MainActivity : ComponentActivity() {
    private lateinit var store: ProfileStore
    private var pendingRelay: Relay? = null

    private val notifications =
        registerForActivityResult(ActivityResultContracts.RequestPermission()) { }

    private val consent = registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
        if (result.resultCode == RESULT_OK) {
            startTunnel()
        } else {
            pendingRelay = null
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        store = ProfileStore(applicationContext)
        setContent {
            NocturneTheme(dark = true) {
                Root(onFinish = { wantsCrypto, name, phrase ->
                    store.update {
                        it.copy(
                            onboarded = true,
                            wantsCrypto = wantsCrypto,
                            displayName = name,
                            phrase = phrase,
                        )
                    }
                })
            }
        }
    }

    private fun connect(
        nodeUrl: String,
        onError: (String?) -> Unit,
        onBusy: (Boolean) -> Unit,
        onRelays: (List<Relay>) -> Unit = {},
    ) {
        onBusy(true)
        onError(null)
        Thread {
            val result = runCatching { RelayDirectory.fetchBlocking(nodeUrl) }
            runOnUiThread {
                onBusy(false)
                result.onSuccess { relays ->
                    onRelays(relays)
                    val relay = relays.firstOrNull()
                    if (relay == null) {
                        onError("This node has no relays registered.")
                    } else {
                        pendingRelay = relay
                        val prepare = VpnService.prepare(this)
                        if (prepare != null) {
                            consent.launch(prepare)
                        } else {
                            startTunnel()
                        }
                    }
                }.onFailure {
                    onError(it.message ?: "Cannot reach the node.")
                }
            }
        }.start()
    }

    private fun askForNotifications() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
        if (checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED) return
        notifications.launch(Manifest.permission.POST_NOTIFICATIONS)
    }

    private fun startTunnel() {
        val relay = pendingRelay ?: return
        askForNotifications()
        val intent = Intent(this, NocturneVpnService::class.java).apply {
            action = NocturneVpnService.ACTION_CONNECT
            putExtra(NocturneVpnService.EXTRA_ENDPOINT, relay.endpoint)
            putExtra(NocturneVpnService.EXTRA_IDENTITY, relay.identityKey)
            putExtra(NocturneVpnService.EXTRA_STATIC, relay.staticKey)
            putExtra(NocturneVpnService.EXTRA_KILL_SWITCH, store.profile.killSwitch)
        }
        ContextCompat.startForegroundService(this, intent)
    }

    private fun disconnect() {
        startService(
            Intent(this, NocturneVpnService::class.java).apply {
                action = NocturneVpnService.ACTION_DISCONNECT
            },
        )
    }

    /** Turn the hosted relay on or off; a failure only costs the toggle. */
    private fun hostRelay(enable: Boolean) {
        runCatching {
            if (enable) {
                TunnelBridge.nativeRelayStart(
                    store.profile.phrase,
                    store.profile.displayName,
                    store.profile.nodeUrl,
                    filesDir.resolve("host-wal").absolutePath,
                    RELAY_PORT,
                    RELAY_PRICE,
                )
            } else {
                TunnelBridge.nativeRelayStop()
            }
        }
    }

    @Composable
    private fun Root(onFinish: (Boolean, String, String) -> Unit) {
        val profile = store.profile
        if (!profile.onboarded) {
            Onboarding(onFinish = onFinish)
            return
        }

        var tab by remember { mutableStateOf(0) }
        var relays by remember { mutableStateOf<List<Relay>>(emptyList()) }
        var busy by remember { mutableStateOf(false) }
        var error by remember { mutableStateOf<String?>(null) }

        val connected = NocturneVpnService.connected.value
        val stats = NocturneVpnService.stats.value

        LaunchedEffect(profile.connectOnLaunch) {
            if (profile.connectOnLaunch && !connected && !busy) {
                connect(profile.nodeUrl, { error = it }, { busy = it })
            }
        }

        Scaffold(
            containerColor = Ink.base950,
            bottomBar = {
                NavigationBar(containerColor = Ink.base900, tonalElevation = 0.dp) {
                    NavItem("VPN", Icons.Filled.Lock, tab == 0) { tab = 0 }
                    if (profile.wantsCrypto) {
                        NavItem("Crypto", Icons.Filled.Star, tab == 1) { tab = 1 }
                    }
                    NavItem("Settings", Icons.Filled.Settings, tab == 2) { tab = 2 }
                }
            },
        ) { padding ->
            Column(Modifier.padding(padding)) {
                Header(profile.displayName)
                when (tab) {
                    1 -> CryptoScreen(
                        profile = profile,
                        balance = "0.00",
                        onEarnToggle = { value ->
                            store.update { it.copy(relayWhenIdle = value) }
                            hostRelay(value)
                        },
                    )
                    2 -> SettingsScreen(
                        profile = profile,
                        version = "0.1.0",
                        onName = { value -> store.update { it.copy(displayName = value) } },
                        onNodeUrl = { value -> store.update { it.copy(nodeUrl = value) } },
                        onReset = { store.update { it.copy(onboarded = false) } },
                    )
                    else -> HomeScreen(
                        profile = profile,
                        relays = relays,
                        connected = connected,
                        stats = stats,
                        busy = busy,
                        error = error,
                        onConnect = {
                            connect(profile.nodeUrl, { error = it }, { busy = it }) { fetched ->
                                relays = fetched
                            }
                        },
                        onDisconnect = { disconnect() },
                        onKillSwitch = { value -> store.update { it.copy(killSwitch = value) } },
                        onConnectOnLaunch = { value -> store.update { it.copy(connectOnLaunch = value) } },
                        onRelayWhenIdle = { value ->
                            store.update { it.copy(relayWhenIdle = value) }
                            hostRelay(value)
                        },
                    )
                }
            }
        }
    }
}

@Composable
private fun Header(name: String) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .background(Ink.base900)
            .padding(horizontal = 18.dp, vertical = 14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            modifier = Modifier
                .size(28.dp)
                .clip(CircleShape)
                .background(Ink.accent.copy(alpha = 0.16f)),
            contentAlignment = Alignment.Center,
        ) {
            Text("N", color = Ink.accentSoft, fontWeight = FontWeight.Bold, fontSize = 13.sp)
        }
        Spacer(Modifier.width(10.dp))
        Column(Modifier.weight(1f)) {
            Text("NOCTURNE", letterSpacing = 3.sp, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
            Text(
                "PRIVATE RELAY NET",
                fontSize = 8.sp,
                letterSpacing = 2.sp,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        if (name.isNotBlank()) {
            Text(name, fontSize = 12.sp, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
}

@Composable
private fun androidx.compose.foundation.layout.RowScope.NavItem(
    label: String,
    icon: ImageVector,
    selected: Boolean,
    onClick: () -> Unit,
) {
    NavigationBarItem(
        selected = selected,
        onClick = onClick,
        icon = { Icon(icon, contentDescription = label, modifier = Modifier.size(20.dp)) },
        label = { Text(label, fontSize = 11.sp) },
        colors = NavigationBarItemDefaults.colors(
            selectedIconColor = Ink.accentSoft,
            selectedTextColor = Ink.accentSoft,
            indicatorColor = Color.Transparent,
            unselectedIconColor = Color(0xFF6E6E7A),
            unselectedTextColor = Color(0xFF6E6E7A),
        ),
    )
}
