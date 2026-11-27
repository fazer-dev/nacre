# Calendar (`glass-calendar`)

Month, week and day views. Events live on this computer ("On this computer") and, once connected, in your Google
calendars, in both directions.

## Using it
- **New:** the button, **N**, double-click a day, or drag across hours in week/day view.
- **Change:** click an event. Drag it to move it, drag its lower edge to change its length (week/day view).
- Local events can repeat daily, weekly, monthly or yearly; delete one occurrence or all of them.
- Keys: arrows (day), PageUp/PageDown (screen), **T** today, **M/W/D** views, **Tab** pick an event, **Enter** open,
  **Delete** remove, **Ctrl+R** / **F5** sync, **Ctrl+W** close. Dates are typed as `2026-11-27`; times as `14:30`,
  `2pm` or `930`; Up/Down step them.

## Connecting Google Calendar (about ten minutes, once)
You create your own small "app" at Google, so no one else's service sits between you and your calendar.

1. Open <https://console.cloud.google.com/> signed in with your Google account and create a project (project picker
   at the top → *New project*; any name, e.g. `Glass Calendar`). Make sure it is the selected project.
2. Enable the API: <https://console.cloud.google.com/flows/enableapi?apiid=calendar-json.googleapis.com> → *Enable*.
3. Menu → **Google Auth platform → Branding** → *Get started*: app name, your support e-mail, **Audience: External**,
   a contact e-mail, agree to the data policy, *Create*.
4. **Google Auth platform → Audience** → **Publish app** (status "In production"). If you leave it in "Testing",
   Google ends the sign-in after **7 days** (and you must add yourself as a test user).
5. **Google Auth platform → Clients → Create client** → Application type **Desktop app** → *Create* → **download the
   JSON now** (the secret can only be downloaded at creation).
6. In Calendar: **Connect Google…** → the path of that file (filled in automatically if it is in `~/Downloads`) →
   **Sign in with Google**. In the browser, pick your account. Google warns that the app is unverified — it is your
   own project; continue (usually under *Advanced*). Tick **both** permissions.
7. Delete the downloaded copy from Downloads; Calendar keeps its own private copy.

If sign-in complains about permissions, add these two under **Google Auth platform → Data access**:
`…/auth/calendar.calendarlist.readonly` and `…/auth/calendar.events`.
Google deletes OAuth clients that are unused for six months; if that happens, repeat step 5.

Sources: Google's pages on OAuth for desktop apps, refresh-token expiry, publishing status and the Calendar API
(developers.google.com/identity/protocols/oauth2, …/oauth2/native-app, support.google.com/cloud/answer/15549945,
developers.google.com/workspace/calendar/api). Console menu names change from time to time.

## How syncing behaves
- At start, every five minutes, shortly after you change something, and on *Sync now*. Events from a year ago onwards.
- Your changes are sent first, then Google's are fetched. Offline changes wait.
- If both sides changed an event, Google's version is shown and yours is kept as a copy on this computer. Anything
  Google refuses is also kept as a copy, and you are told.
- Repeating Google events arrive as separate occurrences: you can edit one occurrence, or delete one or all. Change how
  a series repeats at Google (*Open in Google*).
- Calendars you can only read are read only here.

## Privacy and files
Only two permissions are requested: read the list of calendars, and read and change events. Everything is in
`~/.config/glass-desktop/calendar/`, readable only by you: `events.json`, `google-client.json`, `google-token.json`
(not encrypted: anyone who can read your files can use it). **Disconnect** revokes the permission, removes the Google
events from this computer and keeps unsent changes as local events. You can also revoke it at
<https://myaccount.google.com/permissions>.

## Not done / not tested
**Not yet tried against a real Google account** (tested against a stand-in that follows the documented API, plus a
credential-free check that the real HTTPS connection works). No reminders or notifications, invitations/guests,
time-zone choice per event, ICS import/export or CalDAV. The desktop's calendar widget does not show these events.
