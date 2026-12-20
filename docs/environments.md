# Work Time environments

Anyone should be able to open the public app offline and start a timer or create a task. To sync across computers, users can register or sign in through Clerk Production, including with Google. Registration is open to everyone. No invitation, launcher script or local configuration should be required.

That's the release target. At `4e28085`, the desktop and sync service support this configuration, but production setup and a public build using it still need verification. Don't assume an earlier download has these settings.

## Which environment to use

| Environment                         | Identity and storage                                                             | Who uses it                                                    |
| ----------------------------------- | -------------------------------------------------------------------------------- | -------------------------------------------------------------- |
| Local, signed out                   | A SQLite profile on this computer. No account required.                          | Anyone, including users without a network connection.          |
| Staging                             | Clerk Development, a dedicated staging Worker and its own D1 database.           | Testers with disposable identities and synthetic records only. |
| Production, including public alphas | Clerk Production, a separate production Worker and a new production D1 database. | Public users with real accounts and data.                      |

Alpha describes the maturity of the app. A public alpha that offers sync must use production. Never promote a staging package, copy test accounts or records into production, or switch an existing database between environments.

Staging previously passed email-code sign-in and two-profile sync. The Google test reached the provider prompt only. Don't reuse the old development key or resume hosted staging tests until the operator has [replaced it](deployment.md#rotate-credentials). For local tests, use the isolated fixtures instead. An unconfigured debug build can open Clerk Development.

For a hosted staging test, quit other copies of Work Time and use a disposable OS account with a clean browser. A different data directory alone doesn't isolate browser sessions or OS credentials. Choose **Keep separate** if asked about local work. Signing out or discarding the test profile doesn't erase remote records.

## What crosses the network

Clerk handles sign-in in the system browser. Google sign-in grants identity access through Clerk, not Calendar access. The separate desktop Calendar integration isn't required for sign-in.

Each account has a local profile. Without a sync URL, signing in alone won't sync it. With sync configured, the Worker checks the access token with Clerk, verifies the desktop client ID and uses the verified user ID to select records. The [sync protocol](../sync-service/protocol.ts) accepts tasks, sessions, breaks and water records. The service doesn't store OAuth tokens or collect foreground activity.

Operators: [deploy and verify sync](deployment.md), then [build and check the desktop packages](releases.md).
