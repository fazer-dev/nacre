# Passwords and Keys (the keyring)

`glass-keyring` is the desktop's secret store. It answers the freedesktop **Secret Service** on the session bus
(`org.freedesktop.secrets`), which is what libsecret uses: browsers, chat and mail programs, network tools and anything
that calls `secret-tool`. The session starts it first thing; the bus also starts it on demand from
`packaging/dbus/org.freedesktop.secrets.service` (system images).

- **Open it:** Settings → Privacy & Security → *Passwords and Keys*, or the launcher entry of the same name. It lists what
  programs saved (names and attributes), shows or copies a password, forgets one, adds one, and sets a keyring password.
- **How it is kept:** one keyring ("login", also `aliases/default`) in `~/.local/share/glass-desktop/keyring/`.
  Everything in it (names, attributes, passwords) is AES-256-GCM encrypted; the file is mode 0600.
  - *No password* (default): the key is a random one in a file only you can read, so the keyring opens by itself when
    you sign in. That protects the keyring file from being copied or backed up by mistake, but **not** from a program
    running as you. Disk encryption covers a lost computer.
  - *With a password* (Set a password…): the key comes from it (PBKDF2-SHA256, 200,000 rounds). The keyring is locked
    until it is given: programs that need it get a small "Unlock the keyring" window (`glass-keyring --ask`).
- **Sessions:** `plain` and `dh-ietf1024-sha256-aes128-cbc-pkcs7` (what libsecret asks for).
- **Management interface** for the window and Settings: `org.glass.Keyring` on `/org/glass/Keyring` (status, list, reveal,
  forget, add, unlock, lock, set_password).
- **Not done:** more than one keyring (KWallet-style wallets), automatic unlock with your login password (needs a PAM
  module; the greeter does not hand the password on), item change signals, import from GNOME Keyring or KWallet.

Tests: `cargo test -p glass-keyring` (storage, encryption, the window against the live service, and a real libsecret
client, `secret-tool`, on a private bus: store, find, search, replace, clear, restart).
