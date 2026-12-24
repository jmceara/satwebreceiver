# Administration: the first administrator, users and sessions

How to secure the station from the browser, manage who can use it and see who is signed in. Available
since task 173. The technical rules are in [authentication](../security/authentication.md#first-access) and
[authorization](../security/authorization.md).

## A new station is open

A new installation listens on every network interface and has **no administrator**: anyone who can reach
it can use it and change its settings. A notice at the top of every page says so:
*No administrator exists yet*. Do not expose the station to the internet before you create the
administrator. Creating it makes every other visit ask for a user name and password.

## Create the first administrator

Open **Administration** (menu, *System*), or follow the link in the notice.

**On the station itself** (the browser runs on the same computer as the application, at
`http://127.0.0.1:8790`): enter a *User name* and a *Password*, twice, and press *Create the administrator*. No
code is needed.

**From another computer** (a phone or a laptop on the network): the page also asks for the **setup code**.
The application prints it once in its log when it starts, while no administrator exists, in a line like:

```text
first access: no administrator exists. From another computer, open the web interface and enter this
one-time setup code: ABCDE-FGHIJ-KLMNO-PQRST-UVWXY (valid 60 minutes, single use). ...
```

Read it from the window where the application runs (or the log file of the station) and type it in; capital
letters, small letters and the hyphens do not matter. The code:

- works **once**: the administrator you create uses it up;
- expires after **one hour**; if it expires, or after five wrong attempts, the application prints a new one
  within 15 minutes (a restart also prints a new one);
- is never shown again and is not stored: only a check value is kept, in memory.

If you reach the station through a reverse proxy on the same computer, the code is needed even when you sit
at the station: a proxied request does not count as local.

The user name has 3 to 32 letters, digits, dots, hyphens or underscores, starting with a letter or a digit
(capital letters are kept as typed and ignored when comparing). The password has 12 to 128 characters and must
differ from the user name. After you create the administrator you are signed in, the notice goes and the page
shows the users.

If you lose access, the command `satwebreceiver create-admin --user <name>` creates an administrator from the
computer's command line ([application](../modules/app.md#authentication)).

## Users

**Administration** lists every user with whether the user is enabled, the role, the last sign-in and the
number of open sessions. You need to be an administrator; other users do not see the entry. The screen follows
the layout you chose for list screens (*Configuration → General*, *Layout of list screens*): a user opens beside
the list, in a side panel, on a page of its own or, on a phone, one level at a time. The address names the
user and the section (`/administration/ana/sessions`), so the browser's back button and a copied link work.

| Role | What it can do |
|---|---|
| Viewer | See the dashboard, images, history and status; change nothing |
| Operator | Also control the reception, process and export images |
| Administrator | Everything, including users, security and configuration |

A user has three sections: **Overview** (role, what it allows, state, password, when it was created, last
sign-in and sessions), **Role** and **Sessions**. A disabled user shows the state *Stopped* with the reason
*Disabled*; a user who must choose a new password shows a notice saying so; your own user has the tag *You*.

- **Add user** (under the list): user name, role, first password (twice) and *Must choose a new password at the
  first sign-in* (on by default, because you hand the password to the user). Tell the user the password in
  person; it is not shown again. The new user opens.
- **Role** (the section): choose the role and press *Save*. You are asked first: the user's sessions end and the
  user signs in again with the new role.
- **Disable** and **Enable**: a disabled user cannot sign in and is signed out at once.
- **Reset password**: you set a temporary password; the user is signed out everywhere and must choose their own
  at the next sign-in (the screen *Choose a new password* comes before anything else).
- **End sessions**: signs the user out on every device.
- **Delete**: removes the user and their sessions. It cannot be undone.

The station always keeps **one enabled administrator**: the last one cannot be disabled, demoted or deleted,
and the page says so. Add a second administrator first.

## Sessions

The **Sessions** section of a user lists where that user is signed in: the **device** (the browser's
identification), the **address** it came from, when it signed in, when it was last used and the latest time it
can last (times in UTC). Your own session says *This session*.

- **End session** signs that device out: its next request goes to the sign-in screen with the notice that the
  session ended. You can end any session but your own (use *Sign out* for that).
- **End every other session**, above the list of users, ends all sessions except yours and says how many end.

A session also ends by itself after 8 hours without use or 7 days in all, when the password is changed, and when
the user's role, state or existence changes.

## Your account

Click your name at the bottom of the menu to open **Account**: your user name and role, **Sign out** (this device),
**Sign out everywhere** (every device) and **Change password** (your current password, the new one twice). Changing
the password ends your other sessions and keeps this one. Every signed-in user has this page, not only
administrators.

## File permission warnings at start-up

Directories the station creates itself are made `0750`. A data directory created by an earlier
build can have `0775` folders, which produce these warnings; run `chmod -R o-rwx <dataDir>` once as
the service user (details in [hardening](../security/hardening.md#directories-created-by-the-station)).

On Linux the application checks, each time it starts, that the files holding secrets (the
configuration file, the database, the backups, the keys and the `setup-token`) can be read by their
owner only, and that the data directory, the products and the logs are closed to other users. A path
that is wider than that produces a *Warning* in the *Security* log, naming the path and the command
that fixes it, for example `chmod 600 <file>`. Nothing is changed for you and the application keeps
starting. On Windows the check is not made; restrict the data directory to the service account as
described in [hardening](../security/hardening.md#windows-access-list). The same rules also mean that a
symbolic link placed inside the products, recordings or backups folders is ignored instead of being
followed.

## "threads run without their requested priority" warning

On Linux the station asks for a raised priority for the reception threads and logs one *Warning* when
the system refuses. Reception works normally without it. To grant it, add `LimitNICE=-10` to the
`[Service]` section of the systemd unit (or `AmbientCapabilities=CAP_SYS_NICE`), then restart the
service; the options and their trade-offs are in
[hardening](../security/hardening.md#thread-priority).
