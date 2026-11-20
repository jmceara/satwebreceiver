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

*Administration*, tab **Users**, lists every user with the role, whether the user is *Enabled*, the last sign-in
and the number of open sessions. You need to be an administrator; other users do not see the entry.

| Role | What it can do |
|---|---|
| Viewer | See the dashboard, images, history and status; change nothing |
| Operator | Also control the reception, process and export images |
| Administrator | Everything, including users, security and configuration |

- **Add user**: user name, role, first password (twice) and *Must choose a new password at the first sign-in*
  (on by default, because you hand the password to the user). Tell the user the password in person; it is not
  shown again.
- **Role** (the list in the row): the user's sessions end and the user signs in again with the new role. You
  are asked first.
- **Disable** and **Enable**: a disabled user cannot sign in and is signed out at once.
- **Reset password**: you set a temporary password; the user is signed out everywhere and must choose their own
  at the next sign-in (the screen *Choose a new password* comes before anything else).
- **End sessions**: signs the user out on every device.
- **Delete**: removes the user and their sessions. It cannot be undone.

The station always keeps **one enabled administrator**: the last one cannot be disabled, demoted or deleted,
and the page says so. Add a second administrator first.

## Sessions

Tab **Sessions** lists who is signed in: the user, the **device** (the browser's identification), the
**address** it came from, when it signed in, when it was last used and the latest time it can last (times in
UTC). Your own row says *This session*.

- **End session** signs that device out: its next request goes to the sign-in screen with the notice that the
  session ended. You can end any session but your own (use *Sign out* for that).
- **End every other session** ends all sessions except yours.

A session also ends by itself after 8 hours without use or 7 days in all, when the password is changed, and when
the user's role, state or existence changes.

## Your account

Click your name at the bottom of the menu to open **Account**: your user name and role, **Sign out** (this device),
**Sign out everywhere** (every device) and **Change password** (your current password, the new one twice). Changing
the password ends your other sessions and keeps this one. Every signed-in user has this page, not only
administrators.
