# Software and updates

**Software** (the Software app, `glass-software`; also Settings → General → Software):

| Tab | What it does |
|---|---|
| Installed | Flatpak applications and packages you chose (or everything); filter, details, remove |
| Repositories | Search the Arch repositories; install with an administrator password (`pkexec pacman`) |
| AUR | Search the Arch User Repository; **shows the build script first**; builds in a terminal with `paru` or `yay` |
| Flatpak | Search and install from your Flatpak remotes, open, remove; add Flathub; offers to install Flatpak |
| Updates | Everything that can be updated; starts the update |

Every change shows the exact command and what else would be installed or removed, and runs only after you agree.
A package other packages need cannot be removed; Glass says which need it.

**Settings → Software Updates:** the same list, "Check now", and an optional daily check (off by default) that only
tells you. Updating opens a terminal window.

**Checking for updates** never refreshes the system package database: fresh lists go to a private copy in
`~/.cache/glass-desktop/checkdb` (needs `fakeroot`; without it the list is as old as your last refresh, and says so).
Partial upgrades are unsupported on Arch, so there is no "update one repository package".

**Limits:** AUR packages need `paru` or `yay`; repository search is `pacman -Ss` (no screenshots or ratings);
actual installing and removing has been tested only against a stand-in, not run on a real system by these tests.

Command line: `glass-software [--updates | --flatpak | --aur [WORDS]]`.

## Flathub

The **Flatpak** tab reads the catalogue Flatpak keeps on the computer (AppStream, as Flathub publishes it): with nothing
searched for it lists what is installed and then everything on offer, with icons and summaries. Choosing an application
shows its developer, screenshots (‹ › to go through them), description, licence, version and website. Videos get a
**Watch video** button where an application lists one (few do). Icons and words are read from disk; a screenshot is
downloaded from Flathub over https when it is first looked at (with `curl`, identifying itself only as
`nacre-software`) and kept in the cache folder. The catalogue refreshes when Flatpak updates it.
