# Cloud Sync

Keeps a folder in step with Google Drive, or with another folder, on a schedule. Open **Cloud Sync** from the launcher.

1. **New sync**: give it a name and choose the folder on this computer.
2. **Sync with**
   * **Google Drive**: needs the free tool `rclone` (the button installs it, asking for the administrator password; it is
     on Nacre's install images). **Sign in to Google…** opens Google's own sign-in page in the browser; the resulting
     access token is kept by rclone in `~/.config/rclone/rclone.conf`. Then name a folder in your Drive.
   * **Another folder**: one another program already syncs with Drive, an external disk or a network share. No extra tool
     is needed.
3. **Direction**: upload, download, or both ways (both ways needs rclone; the newer of two edits wins).
4. **When**: weekly (day and hour), daily, or only by hand. **Save** sets a systemd user timer (`nacre-sync-N.timer`),
   so it runs with the window closed; a run missed while the computer was off happens when it is next on. The timer runs
   while you are signed in.

**Run now** syncs at once; **What would change?** only looks. The last run and its log are shown, and a notification
says how a run went.

## Safety

* By default only new and changed files are copied; nothing is removed.
* With **Remove what was removed at the source**, and in two-way syncing, what a side loses or has replaced is moved to
  a dated folder beside it (`…​.removed-files/`, or `Nacre Sync removed files/` in Drive), not deleted. Nothing empties that folder.
* A source folder that is empty or missing never empties the other side; a destination on a disk that is not connected is
  not made up. A whole home folder or disk, or one folder inside the other, is refused.
* Removing a sync removes its schedule and touches no files.

Command line: `glass-sync --list`, `glass-sync --run N`. Settings are in `~/.config/glass-desktop/sync.json`.
