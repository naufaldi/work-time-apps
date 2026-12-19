# Weekly activity

Open **History → Weekly activity**. Tracking starts only after **Enable tracking** and ends when you turn it off, quit, or change profiles. Hiding the window does not stop it. **Pause tracking** drops the foreground probe and saves only the paused duration. Reopening a profile never restarts tracking.

The timer thread samples one foreground app at minute boundaries. Times are estimates, not a log of every switch. After five idle minutes the ledger marks the idle interval Away, including time spent watching a video without input. An Away tag never adds active time. Missed ticks across multiple minutes are treated as sleep. Unidentified apps are not tracked.

| Desktop   | Source                                                                                              | Limits                                                                                                                                                |
| --------- | --------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------- |
| Windows   | Foreground window PID, limited process query for executable name, last input time and input desktop | Protected processes can be unavailable. Non-default input desktops count as locked.                                                                   |
| macOS     | Frontmost running application, session status and elapsed time since input                          | Session lock detection is best effort. No Accessibility or Screen Recording grant.                                                                    |
| Linux X11 | Active window PID, executable basename and XScreenSaver idle time                                   | Requires a window manager publishing the PID and the screen saver extension. A screen saver is not a universal lock detector. Wayland is unsupported. |

No window titles, keystrokes, screenshots, browser content or URLs are read. Browsers show **site unknown**; no browser integration is installed. The ledger is a local SQLite file (`work-time.activity.sqlite3`) beside the current profile’s timer database. It is not part of sync or the timer export. It stays on disk until you delete ranges or remove the profile. Like the timer database it relies on your OS account for local access protection.

Choose **By app** or **By category** to compare weekly totals. **Edit** changes one range or applies a default to that app across weeks. Range edits win. **Ignore app** removes its past detail and excludes future activity until you stop ignoring it. **Delete range** leaves only deleted-minute markers. Neither changes Pomodoros. “Covered” is finished focus time outside deleted minutes, not another amount to add to activity.
