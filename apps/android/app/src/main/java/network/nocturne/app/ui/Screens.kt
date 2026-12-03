package network.nocturne.app.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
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
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import network.nocturne.app.data.Profile
import network.nocturne.app.tunnel.Relay
import network.nocturne.app.tunnel.TunnelStats

@Composable
fun HomeScreen(
    profile: Profile,
    relays: List<Relay>,
    connected: Boolean,
    stats: TunnelStats,
    busy: Boolean,
    error: String?,
    onConnect: () -> Unit,
    onDisconnect: () -> Unit,
    onKillSwitch: (Boolean) -> Unit,
    onConnectOnLaunch: (Boolean) -> Unit,
    onRelayWhenIdle: (Boolean) -> Unit,
) {
    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 18.dp, vertical = 16.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Panel {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Pill(
                    text = if (connected) "protected" else "unprotected",
                    tone = if (connected) Ink.positive else Ink.warning,
                )
                Spacer(Modifier.width(8.dp))
                if (profile.relayWhenIdle) {
                    Pill(text = "relay ready", tone = Ink.accentSoft)
                }
            }
            Spacer(Modifier.height(14.dp))
            Text(
                if (connected) "You are private." else "Your connection is exposed.",
                style = MaterialTheme.typography.displaySmall,
            )
            Spacer(Modifier.height(8.dp))
            Text(
                if (connected) {
                    "Every packet leaves sealed, through a relay that only sees " +
                        "ciphertext and byte counts."
                } else {
                    "Your carrier can see every domain you visit. Connect to " +
                        "route traffic through a volunteer relay."
                },
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(Modifier.height(18.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                Shield(active = connected)
                Spacer(Modifier.width(18.dp))
                Column(Modifier.weight(1f)) {
                    PrimaryButton(
                        text = if (connected) "Disconnect" else "Connect",
                        modifier = Modifier.fillMaxWidth(),
                        enabled = !busy,
                        onClick = if (connected) onDisconnect else onConnect,
                    )
                    Spacer(Modifier.height(8.dp))
                    Text(
                        if (busy) "Reaching the relay registry…" else if (connected) {
                            "Tunnel up"
                        } else {
                            "One tap. No account."
                        },
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
            if (error != null) {
                Spacer(Modifier.height(12.dp))
                Text(error, color = MaterialTheme.colorScheme.error, fontSize = 12.sp)
            }
        }

        Panel {
            SectionLabel("This session")
            Spacer(Modifier.height(10.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                StatCell("Up", formatBytes(stats.bytesUp))
                StatCell("Down", formatBytes(stats.bytesDown))
                StatCell("Flows", stats.flowsOpened.toString())
            }
        }

        Panel {
            SectionLabel("Quick controls")
            Spacer(Modifier.height(4.dp))
            ToggleRow(
                title = "Kill switch",
                subtitle = "Block traffic if the tunnel drops",
                checked = profile.killSwitch,
                onCheckedChange = onKillSwitch,
            )
            ToggleRow(
                title = "Connect on launch",
                subtitle = "Start protected when the app opens",
                checked = profile.connectOnLaunch,
                onCheckedChange = onConnectOnLaunch,
            )
            ToggleRow(
                title = "Relay when idle",
                subtitle = "Serve peers while disconnected",
                checked = profile.relayWhenIdle,
                onCheckedChange = onRelayWhenIdle,
            )
        }

        Panel {
            SectionLabel("Exit relays")
            Spacer(Modifier.height(10.dp))
            if (relays.isEmpty()) {
                Text(
                    "No relays yet. Check the node address in Settings.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            } else {
                relays.take(4).forEach { relay ->
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(vertical = 9.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Column(Modifier.weight(1f)) {
                            Text(
                                relay.endpoint,
                                fontFamily = FontFamily.Monospace,
                                fontSize = 13.sp,
                            )
                            Text(
                                "${relay.capacityMbps} Mbps · ${relay.pricePerMb} NOCT/MiB",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                            )
                        }
                        Pill(text = "cheapest", tone = Ink.accentSoft)
                    }
                }
            }
        }
    }
}

@Composable
private fun Shield(active: Boolean) {
    val ring = if (active) Ink.positive else Ink.warning
    Box(
        modifier = Modifier
            .size(92.dp)
            .clip(CircleShape)
            .background(
                Brush.radialGradient(
                    listOf(ring.copy(alpha = 0.20f), Color.Transparent),
                ),
            ),
        contentAlignment = Alignment.Center,
    ) {
        Box(
            modifier = Modifier
                .size(58.dp)
                .clip(CircleShape)
                .background(Ink.base800),
            contentAlignment = Alignment.Center,
        ) {
            Text(
                if (active) "ON" else "OFF",
                fontSize = 11.sp,
                letterSpacing = 2.sp,
                color = ring,
                fontWeight = FontWeight.SemiBold,
            )
        }
    }
}

@Composable
fun CryptoScreen(
    profile: Profile,
    balance: String,
    onEarnToggle: (Boolean) -> Unit,
) {
    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 18.dp, vertical = 16.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Panel {
            SectionLabel("Balance")
            Spacer(Modifier.height(8.dp))
            Row(verticalAlignment = Alignment.Bottom) {
                Text(
                    balance,
                    fontSize = 38.sp,
                    fontWeight = FontWeight.SemiBold,
                    fontFamily = FontFamily.Monospace,
                )
                Spacer(Modifier.width(8.dp))
                Text(
                    "NOCT",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(bottom = 8.dp),
                )
            }
            Spacer(Modifier.height(4.dp))
            Text(
                if (profile.address == null) {
                    "No address yet. Derive one from your phrase on the node."
                } else {
                    profile.address
                },
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }

        Panel {
            SectionLabel("Earn")
            Spacer(Modifier.height(6.dp))
            Text(
                "Every megabyte a relay forwards is signed by both sides. " +
                    "Receipts settle on chain, so payment is provable and automatic.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(Modifier.height(8.dp))
            ToggleRow(
                title = "Share idle bandwidth",
                subtitle = "Serve peers while the tunnel is down",
                checked = profile.relayWhenIdle,
                onCheckedChange = onEarnToggle,
            )
        }

        Panel {
            SectionLabel("Activity")
            Spacer(Modifier.height(10.dp))
            Text(
                "Nothing yet. Receipts appear here as they settle.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
fun SettingsScreen(
    profile: Profile,
    version: String,
    onName: (String) -> Unit,
    onNodeUrl: (String) -> Unit,
    onReset: () -> Unit,
) {
    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(horizontal = 18.dp, vertical = 16.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Panel {
            SectionLabel("Profile")
            Spacer(Modifier.height(10.dp))
            OutlinedTextField(
                value = profile.displayName,
                onValueChange = onName,
                label = { Text("Display name") },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            Spacer(Modifier.height(10.dp))
            Text(
                "Earning is ${if (profile.wantsCrypto) "on" else "off"} for this device.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }

        Panel {
            SectionLabel("Network")
            Spacer(Modifier.height(10.dp))
            OutlinedTextField(
                value = profile.nodeUrl,
                onValueChange = onNodeUrl,
                label = { Text("Node RPC") },
                singleLine = true,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
                modifier = Modifier.fillMaxWidth(),
            )
            Spacer(Modifier.height(8.dp))
            Text(
                "Relays are read from this node. Keys are pinned when the " +
                    "tunnel opens, so a swapped identity is refused.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }

        Panel {
            SectionLabel("Protocol")
            Spacer(Modifier.height(10.dp))
            InfoRow("Transport", "X25519 + ChaCha20-Poly1305")
            InfoRow("Forwarding", "TCP and DNS over TCP")
            InfoRow("Local stack", "smoltcp, in-process")
            InfoRow("DNS", "1.1.1.1 through the tunnel")
        }

        Panel {
            SectionLabel("About")
            Spacer(Modifier.height(10.dp))
            InfoRow("Version", version)
            InfoRow("Licence", "MIT")
            Spacer(Modifier.height(6.dp))
            Text(
                "Nocturne is open source. The relay never sees your keys or " +
                    "your plaintext.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }

        Panel {
            SectionLabel("Reset")
            Spacer(Modifier.height(6.dp))
            Text(
                "Clears the profile on this device. Your phrase and any " +
                    "balance are untouched.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(Modifier.height(4.dp))
            TextButton(onClick = onReset) {
                Text("Run onboarding again", color = MaterialTheme.colorScheme.error)
            }
        }
    }
}

@Composable
private fun InfoRow(label: String, value: String) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = 5.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            label,
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.weight(1f),
        )
        Text(value, style = MaterialTheme.typography.bodySmall)
    }
}
