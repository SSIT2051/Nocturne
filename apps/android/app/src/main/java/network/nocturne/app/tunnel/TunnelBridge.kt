package network.nocturne.app.tunnel

/**
 * The Rust side of the app: relay client plus the TUN packet loop.
 *
 * `nativeStart` opens the SOCKS front end on loopback; `nativeStartTun` hands
 * the `VpnService` descriptor to the userspace stack, which forwards every
 * accepted flow through that front end.
 */
object TunnelBridge {
    init {
        System.loadLibrary("nocturne_mobile")
    }

    external fun nativeStart(
        relayAddr: String,
        relayIdentity: String,
        relayStatic: String,
        socksPort: Int,
    ): Boolean

    external fun nativeStartTun(fd: Int, mtu: Int, socksPort: Int): Boolean

    external fun nativeStop()

    external fun nativeStats(): String

    /**
     * Serve peers while the tunnel is down. Returns the address the hosted
     * relay signs with, or null when the port could not be opened.
     */
    external fun nativeRelayStart(
        phrase: String,
        account: String,
        nodeUrl: String,
        walDir: String,
        port: Int,
        pricePerMb: Int,
    ): String?

    external fun nativeRelayStop()

    external fun nativeRelayStats(): String
}
