# Bot setup

The setup dialog connects the host to Discord. The host makes a bot,
pastes its token, and adds the bot to a server. The app does every other
step. It reads the bot settings, builds the invite link, finds the server,
checks the channel permissions, and sends a test direct message.

## Before you start

Monsquaz Swap uses a bot that you own. You make it once on Discord. It
takes about 5 minutes.

- You need a Discord account.
- To add the bot, you need **Manage Server** on your Discord server. If you
  do not have it, an admin can add the bot for you. Discord shows only these
  servers in the invite list.
- You need two text channels, for example `#swap-news` and `#swap-reveal`.
  Make them in Discord first.

The dialog intro says both things before step 1.

## Steps

Open **Settings** and select **Add bot token**. The dialog shows three
steps. All steps are open. Only the optional **Public Bot** note is folded.
The first focus is on **Open the Developer Portal**, so the dialog opens at
the top.

### 1. Make a bot on Discord

1. Select **Open the Developer Portal**. The button is directly under the
   step heading. Log in with your Discord account if the browser asks.
2. In the Developer Portal, select **New Application**. Type a name. Server
   members see this name.
3. Tick the box to accept the terms. Select **Create**.
4. In the left menu, select **Bot**.
5. Under **Token**, select **Reset Token**. Your bot is new, so **Reset
   Token** is safe. It makes the first token.
6. Select **"Yes, do it!"**. Discord can ask for your password or 2FA code.
7. Select **Copy**. Paste the token in the app straight away. If you lose
   it, select **Reset Token** again.

Leave the switches on the **Bot** page as they are. The dialog mentions
**Server Members Intent** only next to the test message. See
[Test direct message](#test-direct-message).

The folded note **Optional: stop other people adding your bot** says: "You
can skip this. To stop other people adding your bot, turn off **Public Bot**
on the Bot page. If Discord shows an error, open **Installation**, set
**Install Link** to **None**, and save first." Discord refuses a private bot
with **Discord Provided Link**.

Copy the token from the **Bot** page. The **Client Secret** on the
**OAuth2** page and the **Public Key** on the **General Information** page
do not work. A new **Reset Token** stops the old token. A running bot then
goes offline until you paste the new token.

### 2. Paste the token

Paste the token in **Bot token**. The app checks the token by itself. You
do not select a button.

The dialog tells you where the token goes. The app keeps the token in the
password store of the computer. The app sends the token only to Discord. If
someone sees your token, select **Reset Token** in Discord and paste the new
token in the app.

1. The app checks the shape of the token on this computer. It names a
   pasted Client Secret, Public Key, or Application ID.
2. The app calls `GET /users/@me` and shows the bot name.
3. The app calls `GET /applications/@me`. It reads the application id,
   **Requires OAuth2 Code Grant**, and **Server Members Intent**.

When **Requires OAuth2 Code Grant** is on, the invite fails. The app stops
and shows **Open the Bot page**. Turn the setting off, select **Save
Changes**, and select **Check the Bot page again**.

### 3. Add the bot to your server

Select **Add to server**. Choose your server and select **Continue**. Check
the permissions and select **Authorize**. Discord can ask you to prove you
are human. The app builds the invite link. You do not use the
**Installation** page or the **OAuth2 URL Generator**.

Directly under **Add to server**, above the waiting line, the dialog says:
"Your server is not in Discord's list? You need Manage Server. Select Copy
link and send the link to an admin."

The bot can read and post messages, attach files, and use private threads.
It cannot ban, kick, or change the server.

The dialog always shows the invite link with **Copy link**. The dialog
updates when the bot joins.

The app asks Discord for the bot servers every 4 seconds while the step is
open. You do not select a refresh button. The app stops asking when it finds
a server. When Discord refuses a request, for example with HTTP 429, the
dialog shows "Discord is busy. The app tries again." The app then doubles
the wait, up to one minute. After one minute without a server, the dialog
shows "Still waiting? If you used the install link in the Discord Portal,
use Add to server here instead. Or send the link to an admin." With one
server, the app picks it. With more servers, choose one in **Server**.

Choose the announcement channel and the reveal channel. The app does not
choose them for you. **Save connection** stays disabled until you choose
two different channels. **Host channel** is optional: "A private channel
where the bot sends alerts to you." When a chosen channel is private, the
dialog warns before the save. It shows the permission path in Discord.
Select **Save connection**. The app then checks the channel permissions.
See [Channel checks](#channel-checks).

### After the save

The dialog shows "Connection saved. The bot is online but posts nothing until
you open an event. Next, set up your event."

- **Set up the event** closes the dialog and opens **Setup**. The focus is
  on this button.
- **Send a test message (optional)** sends a direct message to you. The app
  sends it to the owner of the bot application, because you made the bot.
- **Change server or channels** uses the stored token. You do not paste it
  again.
- **Paste a new token** replaces the token, for example after
  **Reset Token**. **Reset Token** stops the old token. The bot is offline
  until you paste the new token.

## What the app asks Discord for

### Scopes

The invite link uses two scopes:

| Scope | Why |
|---|---|
| `bot` | Adds the bot user to the server. |
| `applications.commands` | Lets the bot add the `/swap` command to the server. |

### Permissions

The invite asks for `343597501440`. This is the sum of these permissions:

| Permission | Bit | Why |
|---|---|---|
| View Channel | 1 << 10 | Sees the announcement and reveal channels. |
| Send Messages | 1 << 11 | Posts round openings, deadlines, and the reveal. |
| Embed Links | 1 << 14 | Shows link previews in posts. |
| Attach Files | 1 << 15 | Posts the reveal files. |
| Read Message History | 1 << 16 | Reads its own earlier posts. |
| Create Private Threads | 1 << 36 | Opens the private-thread fallback. |
| Send Messages in Threads | 1 << 38 | Posts the track in that thread. |

The bot needs no administrator permission and no role management.

### Gateway intents

The bot uses only `GUILDS` and `DIRECT_MESSAGES`. Both are not privileged.
**You do not turn on an intent for the bot to work.**

- **Message Content Intent**: not needed. Discord gives the bot the content
  of direct messages to the bot, and the bot reads files only there.
- **Presence Intent**: not needed.
- **Server Members Intent**: optional. Only **Send to someone else** in the
  test step needs it. Without it, the test goes to the bot owner.

## Channel checks

On **Save connection**, the app reads the server roles, the bot roles, and
the channel overwrites. It calculates the bot permissions in each chosen
channel. It refuses the save, names the missing permission and the channel,
and stores no token when:

- The bot cannot view, post, or attach files in a chosen channel.
- **Private-thread fallback** is on and the bot cannot open private threads
  in the announcement channel.
- **Private-thread fallback** is on and the announcement channel is an
  announcement-type channel. Private threads work only in text channels.

The invite gives the bot a role with the name of the bot. A private channel
hides itself from that role. The error names the role and the path:
"Select the gear (Edit Channel) next to #channel → Permissions. Add {bot
name} (Add members or roles, or + under Advanced permissions). Allow View
Channel and Send Messages." Then select **Check again**. The app tries the
save again. Under the error, the dialog says "No permission to change the
channel? Send this message to an admin." **Copy message** copies the error.

**Private-thread fallback**: if a person blocks direct messages, the bot
opens a private thread that only that person and the moderators can see. To
turn it off, open **Settings → Discord connection**.

## Token storage

- The token is stored in the OS password store with the service
  `dev.monsquaz.swap` and the account `discord-bot-token`. This is Windows
  Credential Manager, the macOS Keychain, or the Linux Secret Service.
- The app sends the token only to Discord.
- The token is never in `host-settings.json`, SQLite, the audit log, a URL, or
  a log line.
- The UI holds the token only while the host types it. The form clears the
  token after a successful save.
- The app shows only the bot identity and a storage label after a save.

### Keychain unavailable

The app never stores plaintext. When the keychain is unavailable, the setup
dialog offers **Use this session only**. This option keeps the token in process
memory only. The bot stops when the app quits. The host must enter the token
again after a restart. The app clears a stale session label at startup.

## Channel mapping

The setup service reads the guild channels from Discord. It accepts text and
announcement channels only. It stores the channel id and the channel name.
Discord is the source of the name.

The host channel is optional. Host alerts and the bot lock message go to the
host channel. Without a host channel, they go to the announcement channel.
Make the host channel private. Private threads for blocked direct messages
stay in the announcement channel.

## Roles

The app does not map Discord roles. Event membership comes from
`/swap join`. The bot role from the invite is the only role. A role gate is
a future event setting.

## Test direct message

The test message uses the `DiscordPort` adapter. The adapter opens the direct
message channel, sends one message, and returns the Discord message id. The
app does not send a file in the test.

The app sends the test to the owner of the bot application. The dialog
says "The test goes to you ({name}), because you made the bot." For a team
application, the app uses the team owner. The app reads the owner from
`GET /applications/@me` when the host saves the connection. If Discord does
not name an owner, the app still saves the connection and asks the host to
choose a person.

To send the test to a different person, select **Send to someone else** and
choose a member of the server. The app shows this button only when **Server
Members Intent** is on. Otherwise, the dialog shows **Open the Bot page**. On
that page, under **Privileged Gateway Intents**, turn on **Server Members
Intent** and select **Save Changes**. Then select **Check the Bot page
again**. The app
does not ask for a Discord ID.

The app does not turn on the intent for you. Discord documents
`PATCH /applications/@me` for the limited intent flags, but the app does not
change the application settings of the host.

## Host timezone and release

The app stores the host IANA zone in the host settings. The event copies the
zone when the host creates the event. The async release time is a wall-clock
time in that stored zone. A change to the host settings does not change an
event that already exists. To use a new zone, create a new event after the
change. The event keeps its local release time across DST. The app moves a
spring-forward gap time forward by the gap width and uses the earlier offset
for an ambiguous time.

## Verification

```bash
cargo test -p swap-discord
cargo test -p monsquaz-swap
pnpm --dir ui test
```

The unit tests use a fake directory and a fake token store. The adapter tests
use a local mock of the Discord API. A manual live check needs a bot token, a
server where you have Manage Server, and two text channels.

## Troubleshooting

| What you see | Cause | Fix |
|---|---|---|
| "This looks like the Client Secret" | You copied from the **OAuth2** page. | Copy the token from the **Bot** page. |
| "This is the Public Key" or "the Application ID" | You copied from **General Information**. | Copy the token from the **Bot** page. |
| "Discord does not accept this token" (`MSW-BOT-001`) | The token is old or cut short. Another **Reset Token** stops the old token. | Select **Reset Token** again and paste the new token. |
| "Turn off Requires OAuth2 Code Grant" (`MSW-BOT-013`) | The setting is on, and the invite fails. | Select **Open the Bot page**, turn it off, select **Save Changes**, then **Check the Bot page again**. |
| Your server is not in the Discord invite list | You do not have **Manage Server** there. | Select **Copy link** and send the link to the server owner or an admin. |
| "Waiting for the bot to join a server" stays | The invite was not completed. | Select **Add to server** again and select **Authorize**. |
| "The bot cannot post in #channel" (`MSW-BOT-014`) | A channel overwrite hides the channel from the bot role. | Select the gear (Edit Channel) next to the channel → Permissions. Add the bot and allow the named permissions. Then select **Check again**. Without that permission, select **Copy message** and send it to an admin. |
| "Discord is busy. The app tries again." | Discord refused the server search, for example with HTTP 429. | Wait. The app tries again with a longer wait. |
| "The bot cannot make private threads" (`MSW-BOT-014`) | The fallback needs thread permissions. | Allow **Create Private Threads** and **Send Messages in Threads**, or turn off **Private-thread fallback**. |
| "The person blocks direct messages" (`MSW-BOT-006`, Discord 50007) | The person turned off direct messages from server members. | In Discord, open **Privacy Settings** for the server and turn on **Direct Messages**. |
| The bot goes offline with close code 4014 | The app asked for an intent that is off. The app asks for no privileged intent, so report this as a bug. | Send the audit log to the maintainers. |
| The bot goes offline with close code 4004 | The token was reset after the save. | Select **Paste a new token**. |
| Someone saw the token | The token gives full control of the bot. | Select **Reset Token** in Discord, then **Paste a new token** in the app. |

## Rollback

The setup service adds no database migration. To remove the connection:

1. Select **Settings**.
2. Select **Reconnect bot**.
3. Select **Remove connection**.
4. Select **Confirm remove**.

The app deletes the stored token and the non-secret mapping. The Discord bot
and its messages stay on Discord. To remove the bot from your server, kick
it in Discord. If the computer has no keychain store, the
removal succeeds. If the keychain is locked, the app clears the in-memory
session but keeps the mapping. Unlock the keychain and select **Remove
connection** again.
