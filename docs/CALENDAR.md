# Calendar (`glass-calendar`)

Month, week and day views of events kept on this computer. Nothing is sent over the network.

## Using it
- **New:** the button, **N**, double-click a day, or drag across hours in week/day view.
- **Change:** click an event. Drag it to move it, drag its lower edge to change its length (week/day view; events that
  repeat are changed in their form).
- Events can repeat daily, weekly, monthly or yearly; delete one occurrence or all of them.
- Keys: arrows (day), PageUp/PageDown (screen), **T** today, **M/W/D** views, **Tab** pick an event, **Enter** open,
  **Delete** remove, **Ctrl+W** close. The mouse's back and forward buttons change the screen. Dates are typed as
  `2026-11-27`; times as `14:30`, `2pm` or `930`; Up/Down step them.

## Files
`~/.config/glass-desktop/calendar/events.json`, readable only by you. Saved in one step after every change; a damaged
file is set aside, never overwritten. Only one Calendar runs at a time. A file from the earlier version with Google
sync still opens.

## Not there
Reminders, invitations, adding calendars, import/export (.ics), CalDAV or Google sync (removed on request).
