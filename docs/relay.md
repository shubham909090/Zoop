# Testing Pairkite across networks

Use [current Zoop clients](../README.md#start-in-a-minute) on both computers. Leave the Mac on Wi-Fi and connect the Windows laptop to a phone hotspot. Create an invite on Windows, paste it on the Mac and press **Join**. Compare the six digits on a trusted call and start with **View** only. End the session when finished.

Try the default [automatic fallback](guide.md#networking) on both devices first. The following procedures are for testing a specific TURN service or running your own infrastructure. Configuring a private network disables the public iroh fallback on that computer. The relay operator sees connection metadata and traffic volume. Pairing and access still need approval.

## One-hour Mac helper test

1. On the Mac, use [rstream’s free test generator](https://rstream.io/tools/turn-server) to download a temporary credentials file to Downloads. This service is for short interoperability checks only. Keep the file private.
2. From this checkout, run the following with Node 22 or newer. Adjust the executable path to your installed app. A second argument can specify the downloaded file if the name differs.

```sh
node scripts/relay/trial.mjs /Applications/Pairkite.app/Contents/MacOS/Pairkite
```

3. Use the temporary helper window to join. To check status, run the command printed by the launcher with the same app executable. Normal agent registrations point to your ordinary profile. Leave them unchanged.
4. Quit the test app. The launcher removes its temporary profile, saved pairings and copy of the settings on normal exit. Delete the downloaded file yourself when finished. The issuer controls expiry and may limit test traffic.

## Private Coturn configuration

For longer use, choose an authenticated TURN provider or a machine with a reachable IPv4 address running [Coturn](https://github.com/coturn/coturn). A laptop behind a mobile hotspot generally cannot accept unsolicited inbound internet traffic. Running a TURN server there does not give it a public route.

To generate configuration for a dedicated server, run this from a trusted checkout. Supply the server's public IPv4 address, optionally followed by its local IPv4 address for a static one-to-one NAT mapping.

```sh
node scripts/relay/create.mjs PUBLIC_IPV4
```

The command only writes files. The new private directory under your home contains two secrets.

- Use `turnserver.conf` with a separate, non-root Coturn instance in a private writable directory. Its local database path is relative to that directory. Run `turnserver -c ./turnserver.conf` there. It requires TCP and UDP 3478 for clients, and UDP 49160–49223 for relay traffic. Check your network policy and provider costs first. Keep private networks and metadata services inaccessible to the relay. Never expose a testing configuration.
- Transfer `network.json` securely to the helper's [app profile](guide.md#networking) while the app is closed. Preserve any existing custom signaling settings. Restrict the file to the local user. Restart Pairkite. A custom configuration disables app update checks.

This starter config uses a single random, reusable account for a trusted helper, with per-user and total quotas. It supports UDP and TCP connections to the relay. It has no TLS listener. It is for a private deployment. Never bundle either file with the app or share one account across public installations. Rotate by generating a new pair of files, replacing the server configuration, restarting Coturn and replacing the helper configuration. To revoke immediately, stop that dedicated instance.

## Verification

See the [local route tests](../qa/session/README.md#test-coturn-locally) and [cross-machine check](../qa/session/README.md#cross-machine-read-only-check). The loopback test deliberately allows local peers and uses disposable credentials. It never installs or starts a system service.
