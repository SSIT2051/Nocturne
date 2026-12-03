package network.nocturne.app.ui

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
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
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import network.nocturne.app.data.Profile
import java.security.SecureRandom

private val WORDS = listOf(
    "amber", "anchor", "aspen", "atlas", "aurora", "basalt", "beacon", "birch",
    "bramble", "breeze", "canyon", "cedar", "cinder", "citrus", "clover", "cobalt",
    "comet", "copper", "coral", "cove", "crimson", "crystal", "cypress", "dawn",
    "delta", "drift", "dune", "dusk", "ember", "estuary", "falcon", "fern",
    "flint", "fog", "forest", "frost", "garnet", "glacier", "granite", "grove",
    "harbor", "hazel", "hollow", "indigo", "island", "ivory", "jasper", "juniper",
    "kelp", "lagoon", "lantern", "larch", "lumen", "maple", "marble", "meadow",
    "mesa", "mist", "monsoon", "moss", "nebula", "night", "north", "oak",
    "obsidian", "ocean", "olive", "onyx", "orbit", "otter", "pebble", "pine",
    "plum", "prairie", "quartz", "quill", "rain", "raven", "reef", "ridge",
    "river", "rowan", "ruby", "saffron", "sage", "sand", "shadow", "silk",
    "silver", "slate", "snow", "solar", "sparrow", "spruce", "star", "stone",
    "storm", "summit", "surf", "tide", "timber", "topaz", "trail", "tundra",
    "umber", "valley", "velvet", "violet", "willow", "wind", "winter", "wolf",
    "zenith", "zephyr", "acorn", "alder", "arrow", "bay", "bloom", "cloud",
    "elm", "field", "haze", "iris", "jade", "kite", "lake",
)

private fun newPhrase(): String {
    val random = SecureRandom()
    return (0 until 12).map { WORDS[random.nextInt(WORDS.size)] }.joinToString(" ")
}

/**
 * Four screens, the same four the web build and the desktop shells show:
 * welcome, the earning question, the recovery phrase, and a display name.
 */
@Composable
fun Onboarding(
    onFinish: (wantsCrypto: Boolean, name: String, phrase: String) -> Unit,
) {
    var step by remember { mutableStateOf(0) }
    var wantsCrypto by remember { mutableStateOf<Boolean?>(null) }
    var restore by remember { mutableStateOf(false) }
    var phrase by remember { mutableStateOf(newPhrase()) }
    var typedPhrase by remember { mutableStateOf("") }
    var name by remember { mutableStateOf("") }

    val activePhrase = if (restore) typedPhrase else phrase

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(
                Brush.verticalGradient(
                    listOf(Ink.base950, Ink.base900, Ink.base950),
                ),
            ),
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(horizontal = 22.dp, vertical = 28.dp),
        ) {
            Brand()
            Spacer(Modifier.height(28.dp))

            when (step) {
                0 -> WelcomeStep(
                    onStart = { step = 1 },
                    onRestore = {
                        restore = true
                        step = 1
                    },
                )

                1 -> EarnStep(
                    onChoose = {
                        wantsCrypto = it
                        step = 2
                    },
                )

                2 -> PhraseStep(
                    restore = restore,
                    phrase = phrase,
                    typedPhrase = typedPhrase,
                    onTypedPhrase = { typedPhrase = it },
                    onContinue = { step = 3 },
                )

                else -> NameStep(
                    name = name,
                    onName = { name = it },
                    onFinish = {
                        onFinish(wantsCrypto == true, name.trim(), activePhrase)
                    },
                )
            }
        }
    }
}

@Composable
private fun Brand() {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Box(
            modifier = Modifier
                .size(34.dp)
                .clip(CircleShape)
                .background(Ink.accent.copy(alpha = 0.16f)),
            contentAlignment = Alignment.Center,
        ) {
            Text("N", color = Ink.accentSoft, fontWeight = FontWeight.Bold)
        }
        Spacer(Modifier.width(10.dp))
        Column {
            Text(
                "NOCTURNE",
                fontWeight = FontWeight.SemiBold,
                letterSpacing = 3.sp,
                fontSize = 13.sp,
            )
            Text(
                "PRIVATE RELAY NET",
                fontSize = 9.sp,
                letterSpacing = 2.sp,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
private fun WelcomeStep(onStart: () -> Unit, onRestore: () -> Unit) {
    Text(
        "Private internet,\npaid in NOCT.",
        style = MaterialTheme.typography.displaySmall,
    )
    Spacer(Modifier.height(12.dp))
    Text(
        "One tap seals your traffic and sends it through a volunteer relay. " +
            "No account, no logs, no company in the middle.",
        style = MaterialTheme.typography.bodyMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
    Spacer(Modifier.height(18.dp))
    Panel {
        Text("Free, open source, and yours", style = MaterialTheme.typography.titleSmall)
        Spacer(Modifier.height(6.dp))
        Text(
            "No account, no telemetry, no subscription. The source is published, " +
                "so you can read what runs and rebuild it. Relays are volunteers; " +
                "the ledger only moves value between people who chose to earn it.",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
    Spacer(Modifier.height(18.dp))
    PrimaryButton("Get started", Modifier.fillMaxWidth(), onClick = onStart)
    Spacer(Modifier.height(10.dp))
    TextButton(onClick = onRestore, modifier = Modifier.fillMaxWidth()) {
        Text("I already have a phrase")
    }
}

@Composable
private fun EarnStep(onChoose: (Boolean) -> Unit) {
    Text("Do you want to earn?", style = MaterialTheme.typography.displaySmall)
    Spacer(Modifier.height(10.dp))
    Text(
        "Relays get paid for the bytes they carry. Your phone can serve as a " +
            "relay while it is idle and collect NOCT for it.",
        style = MaterialTheme.typography.bodyMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
    Spacer(Modifier.height(22.dp))

    ChoiceCard(
        title = "Yes, let me earn NOCT",
        body = "Share idle bandwidth and receive payments on-chain.",
        accent = true,
        onClick = { onChoose(true) },
    )
    Spacer(Modifier.height(12.dp))
    ChoiceCard(
        title = "No, just the VPN",
        body = "Connect only. You can turn earning on later in settings.",
        accent = false,
        onClick = { onChoose(false) },
    )
}

@Composable
private fun ChoiceCard(
    title: String,
    body: String,
    accent: Boolean,
    onClick: () -> Unit,
) {
    Surface(
        shape = RoundedCornerShape(14.dp),
        color = if (accent) Ink.accent.copy(alpha = 0.10f) else MaterialTheme.colorScheme.surface,
        border = BorderStroke(
            1.dp,
            if (accent) Ink.accent.copy(alpha = 0.35f) else MaterialTheme.colorScheme.outline,
        ),
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onClick),
    ) {
        Column(Modifier.padding(18.dp)) {
            Text(title, style = MaterialTheme.typography.titleMedium)
            Spacer(Modifier.height(4.dp))
            Text(
                body,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
    }
}

@Composable
private fun PhraseStep(
    restore: Boolean,
    phrase: String,
    typedPhrase: String,
    onTypedPhrase: (String) -> Unit,
    onContinue: () -> Unit,
) {
    Text(
        if (restore) "Restore your identity" else "Save your phrase",
        style = MaterialTheme.typography.displaySmall,
    )
    Spacer(Modifier.height(10.dp))
    Text(
        if (restore) {
            "Type the twelve words, in order."
        } else {
            "These twelve words are your identity. Anyone who has them can " +
                "spend from this account. Nothing is stored on a server."
        },
        style = MaterialTheme.typography.bodyMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
    Spacer(Modifier.height(18.dp))

    if (restore) {
        OutlinedTextField(
            value = typedPhrase,
            onValueChange = onTypedPhrase,
            modifier = Modifier.fillMaxWidth(),
            minLines = 3,
            placeholder = { Text("twelve words, in order") },
        )
    } else {
        Surface(
            shape = RoundedCornerShape(12.dp),
            color = MaterialTheme.colorScheme.surfaceVariant,
            border = BorderStroke(1.dp, MaterialTheme.colorScheme.outline),
            modifier = Modifier.fillMaxWidth(),
        ) {
            Column(Modifier.padding(14.dp)) {
                phrase.split(" ").forEachIndexed { index, word ->
                    Row(Modifier.padding(vertical = 3.dp)) {
                        Text(
                            "${index + 1}.",
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            fontSize = 12.sp,
                            modifier = Modifier.width(26.dp),
                        )
                        Text(word, fontSize = 14.sp)
                    }
                }
            }
        }
    }

    Spacer(Modifier.height(20.dp))
    PrimaryButton(
        text = "Continue",
        modifier = Modifier.fillMaxWidth(),
        enabled = if (restore) typedPhrase.trim().split(" ").size >= 12 else true,
        onClick = onContinue,
    )
}

@Composable
private fun NameStep(name: String, onName: (String) -> Unit, onFinish: () -> Unit) {
    Text("What should we call you?", style = MaterialTheme.typography.displaySmall)
    Spacer(Modifier.height(10.dp))
    Text(
        "Only used on this device, in this interface. You can leave it blank.",
        style = MaterialTheme.typography.bodyMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
    Spacer(Modifier.height(18.dp))
    OutlinedTextField(
        value = name,
        onValueChange = onName,
        modifier = Modifier.fillMaxWidth(),
        singleLine = true,
        placeholder = { Text("traveller") },
        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Text),
    )
    Spacer(Modifier.height(20.dp))
    PrimaryButton("Enter Nocturne", Modifier.fillMaxWidth(), onClick = onFinish)
    Spacer(Modifier.height(16.dp))
    Text(
        "You can change any of this later in Settings.",
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        textAlign = TextAlign.Center,
        modifier = Modifier.fillMaxWidth(),
    )
}

/** Kept for symmetry with the profile record the caller writes. */
fun Profile.withOnboarding(wantsCrypto: Boolean, name: String): Profile =
    copy(onboarded = true, wantsCrypto = wantsCrypto, displayName = name)
