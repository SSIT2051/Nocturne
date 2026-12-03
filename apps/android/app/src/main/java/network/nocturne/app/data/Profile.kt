package network.nocturne.app.data

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/**
 * Everything the interface needs to remember between launches. The tunnel
 * itself keeps no state on disk; this is only presentation and preferences.
 *
 * `phrase` is the device's signing key. It is stored in the app's private
 * SharedPreferences for now, which is readable by root and by ADB backups;
 * moving it to EncryptedSharedPreferences backed by the Android Keystore is
 * the next step, and the field is kept separate so that move is local.
 */
data class Profile(
    val onboarded: Boolean = false,
    val wantsCrypto: Boolean = false,
    val displayName: String = "",
    val address: String? = null,
    val nodeUrl: String = "http://10.0.2.2:8545",
    val killSwitch: Boolean = true,
    val connectOnLaunch: Boolean = false,
    val relayWhenIdle: Boolean = true,
    val phrase: String = "",
)

class ProfileStore(context: Context) {
    private val prefs = context.getSharedPreferences("nocturne", Context.MODE_PRIVATE)

    var profile by mutableStateOf(read())
        private set

    private fun read() = Profile(
        onboarded = prefs.getBoolean("onboarded", false),
        wantsCrypto = prefs.getBoolean("wantsCrypto", false),
        displayName = prefs.getString("displayName", "").orEmpty(),
        address = prefs.getString("address", null),
        nodeUrl = prefs.getString("nodeUrl", null) ?: "http://10.0.2.2:8545",
        killSwitch = prefs.getBoolean("killSwitch", true),
        connectOnLaunch = prefs.getBoolean("connectOnLaunch", false),
        relayWhenIdle = prefs.getBoolean("relayWhenIdle", true),
        phrase = prefs.getString("phrase", "").orEmpty(),
    )

    fun update(transform: (Profile) -> Profile) {
        val next = transform(profile)
        profile = next
        prefs.edit()
            .putBoolean("onboarded", next.onboarded)
            .putBoolean("wantsCrypto", next.wantsCrypto)
            .putString("displayName", next.displayName)
            .putString("address", next.address)
            .putString("nodeUrl", next.nodeUrl)
            .putString("phrase", next.phrase)
            .putBoolean("killSwitch", next.killSwitch)
            .putBoolean("connectOnLaunch", next.connectOnLaunch)
            .putBoolean("relayWhenIdle", next.relayWhenIdle)
            .apply()
    }
}
