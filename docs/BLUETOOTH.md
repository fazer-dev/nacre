# Bluetooth

## Where
- **Taskbar**: the Bluetooth sign beside the other status icons (crossed out when off, a dot when something is
  connected). Click: on/off, paired devices with battery and Connect/Disconnect, "Add a device", Settings.
- **Settings › Bluetooth**: on/off, "Visible to other devices", **Add a device** (searches while the page is open, at most
  two minutes; Pair/Cancel), My devices (connect, connect automatically, battery, send files, forget), game controller
  test.
- **Files**: right-click files › **Send with Bluetooth…** (progress and Stop in the usual card).
- **Quick Settings**: on/off.

## Pairing and security
The Glass session is BlueZ's pairing agent. It asks before anything is accepted: compare a number, type a PIN or
passkey, type a shown code on the device, allow a device or a service, accept a file. Enter only confirms a number
comparison or a code you typed; allowing a device and accepting a file need a click. Unanswered questions are refused
after a minute. Pairing a device also marks it trusted (it reconnects by itself) and connects it.

Received files go to Downloads (never over an existing file; folder parts and leading dots are removed from the sender's
file name).

## Parts and packages
`crates/glass-shell/src/bluez.rs` talks to `org.bluez` on the system bus and `obexd` on the session bus. Packages:
`bluez`, `bluez-utils`, `bluez-obex` (file transfer), PipeWire for audio. `GLASS_NO_BLUETOOTH=1` turns the session part
off. A nested Glass window does not register an agent and uses `bluetoothctl` for the simple actions.

## Tested
Against stand-in BlueZ and obexd services on a private bus: the pop-up, power, search, number and PIN pairing, refusal,
visibility, forgetting, receiving a file, BlueZ going away (`cargo test -p glass-shell --lib bluetooth_taskbar`), and
sending from Files (`cargo test -p glass-files send_with_bluetooth`).

**Not tested with real hardware**: no device was paired, connected or sent anything through this code on this computer
(its Bluetooth was left as it was). Not done: renaming devices, choosing audio profiles, network sharing, more than one
adapter in the interface (the first powered one is used).
