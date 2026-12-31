# Privacy

Zoop has no accounts, no analytics and no tracking. The people who make Zoop receive nothing about you or what you do with it.

**On your own computer.** Your AI app talks to Zoop through a private connection on the same machine. What Zoop reads from your windows goes to that AI app. If the app uses an online model, its provider receives that text under its own policy. With a model running on your computer, it stays there.

**When it follows you.** Zoop notices your clicks and typing only while your agent asks it to follow you or a rule of yours is on. What the agent gets is a list in words, kept in memory only and gone ten minutes after it stops. Password boxes are left out. Routines you save and rules stay on that computer until you delete them.

**With another computer.** The two computers talk directly, encrypted, and only after the owner pressed Allow. A linked computer needs that once; you can change or remove it at any time. To find each other, computers in a help session use public services: PeerJS (introduces the two computers), Google STUN (finds a direct route) and, on difficult networks, iroh relays (pass the encrypted traffic along). Linked computers use iroh's address lookup and relays, and Zoop stays reachable for them while it runs. These services can see connection details such as IP addresses, timing and amount of traffic. They cannot read the content. You can [use your own servers](docs/guide.md#networking) instead.

**Kept on your computer.** History (summaries, and photos or recordings you asked for), saved devices, linked computers and your choices stay in Zoop's folder until you clear them. Pairing secrets are encrypted by the operating system. Passwords and private fields are left out of what the AI sees when the app marks them as private.

**Updates.** The app asks GitHub for new versions about 30 seconds after it starts and every six hours. GitHub sees that request like any other visit. Installing the npm package contacts npm.

**Deleting everything.** Clear History in the app, forget saved devices, remove linked computers, then delete Zoop and its folder: `~/Library/Application Support/Zoop Lab` on Mac, `%APPDATA%\Zoop Lab` on Windows.

Questions: [open an issue](https://github.com/shubham909090/Zoop/issues). For anything sensitive, use [private reporting](https://github.com/shubham909090/Zoop/security/advisories/new).
