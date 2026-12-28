# rurter

A command line mail sorter written in Rust. It files your inbox into folders, based on rules you write.

Outlook, Hotmail and Gmail are supported.

## Requirements

- A recent stable [Rust](https://rustup.rs) (built with 1.96)
- macOS or Linux (the project does not build on Windows yet)
- An Outlook, Hotmail or Gmail account
- An application registered with Microsoft or Google (see below)

## Setup

### 1. Register the application

On the [Azure portal](https://portal.azure.com), under "App registrations":

1. Create a registration that accepts personal Microsoft accounts.
2. Under "Authentication", add the "Mobile and desktop applications" platform with the redirect URI `http://localhost`.
3. Copy the "Application (client) ID".

### 2. Provide the client ID

Create a `.env` file at the project root:

```
AZURE_CLIENT_ID=your-client-id
```

### 3. Sign in

```bash
cargo run -- login
```

Your browser opens the Microsoft sign-in page. `rurter` asks for permission to read and modify your mail.

## Gmail setup

In the [Google Cloud console](https://console.cloud.google.com):

1. Create a project and enable the **Gmail API**.
2. In "Google Auth Platform", choose an **External** audience, then set the publishing status to **In production**. In "Testing" status the session expires after 7 days.
3. Under "Clients", create a client of type **Desktop app**.
4. Add its ID and secret to `.env`:

```
GOOGLE_CLIENT_ID=your-client-id
GOOGLE_CLIENT_SECRET=your-client-secret
```

Then sign in:

```bash
cargo run -- login --mailbox gmail
```

Google warns that the app is not verified, since it is your own: continue through "Advanced". `rurter` asks for the `gmail.modify` permission.

With Gmail, folders are labels: a sorted email gets the label and leaves the inbox.

For Docker, sign in with `just docker-login --mailbox gmail`.

## Commands

| Command | What it does | Changes the mailbox |
|---|---|---|
| `login` | Connects your mailbox | No |
| `list` | Shows the latest emails and their category | No |
| `senders` | Shows the most frequent senders | No |
| `history` | Shows the latest moved emails | No |
| `forget` | Erases the emails kept locally to avoid downloading them again | No |
| `undo --dry-run` | Shows what `undo` would bring back | No |
| `undo` | Moves the emails of the last sort back to the inbox | Yes |
| `sort --dry-run` | Shows the folders to create and the emails to move | No |
| `tui` | Browses that plan full screen, then sorts the checked emails or undoes the last sort | After confirmation |
| `sort` | Creates the folders and moves the emails, **without asking** | Yes |
| `watch` | Runs `sort` again and again, every 24 hours | Yes |

Without any command, `cargo run` opens a full-screen interface to pick a connected mailbox and browse what a sort would do. Nothing moves until you confirm: `Space` unchecks an email or a folder, `s` sorts, `u` undoes the last sort, `e` lists the senders, and `f` then keeps only those without a rule. `Enter` on one of them creates a rule: pick or type a folder, `Tab` chooses between the address, the whole domain and the display name. The rule is added at the end of the rules file. On a sender that already has one, `Enter` changes its folder, or removes it after `Tab`. To show your own names there, write them in `labels.toml`, next to the rules, one per account: `news = "Newsletters"`.

Run each one with `cargo run -- <command>`. Use `--help` to see its options, such as `--limit` for the number of emails read.

The command output is in French for now.

To get started:

```bash
cargo run -- senders
cargo run -- sort --dry-run
cargo run -- sort --limit 10
```

## Shortcuts

With [`just`](https://github.com/casey/just) installed, `just` lists the shortcuts: `just dry-run`, `just sort --limit 10`, `just check`, `just up`, `just logs`... It is optional.

## Mailboxes

Commands work on Outlook by default; `--mailbox gmail` picks Gmail.

To use several accounts, give each one a name. `--mailbox` is only needed when you connect it:

```bash
rurter login --account news --mailbox gmail
rurter senders --account news
rurter sort --account news
```

Names use letters, digits and hyphens. Without `--account`, the account is named after its provider (`outlook` or `gmail`). Rules, history and `undo` are separate for each account.

## Rules

Each account has its own rules, in `rules-<account>.toml`, for example `rules-outlook.toml` or `rules-news.toml`. The file is read from the current directory, then in `config/`, or else in the `rurter` configuration directory. `--rules` picks another file. The file is not versioned, since it contains your senders.

```toml
[[rule]]
sender = "info@example.com"
category = "Invoices"

[[rule]]
domain = "sncf-connect.com"
category = "Travel"

[[rule]]
subject_contains = "newsletter"
category = "Newsletters"

[[rule]]
sender = "ads@example.com"
category = "Indésirables"
```

- A rule has exactly one criterion: `sender`, `sender_name`, `domain` (subdomains included) or `subject_contains`.
- `sender_name` is the exact display name, case aside. It tells apart several newsletters sent from one address; `senders` shows it.
- The first matching rule wins.
- Each category becomes a top-level folder.
- `Indésirables` is a reserved name: those emails go to the junk folder.
- Emails matching no rule stay in the inbox.

No email is ever deleted. `undo` brings back the last sort; run it again for the one before. Fix your rules afterwards, or the next sort will move the same emails again. Folders created by `rurter` are kept.

## Continuous sorting

```bash
cargo run -- watch                  # every 24 hours
cargo run -- watch --interval 60    # in minutes
cargo run -- watch --all-accounts   # every connected account
```

With `--all-accounts`, each account is sorted with its own `rules-<account>.toml`, and an account without that file is skipped. A failing account does not stop the others.

`watch` reads the latest 500 emails of the inbox (`--limit`). It sorts at once, then at every interval, until you press `Ctrl+C` or send `SIGTERM`. It finishes the sort in progress before stopping. Rules are read again each time, so you can edit them without restarting. A failed run is reported and retried 15 minutes later. A lost session stops it, except with `--all-accounts`, where it is reported at each run.

It only runs while the program is open and the computer awake.

## Environment variables

They can be set in `.env`.

| Variable | Default | Role |
|---|---|---|
| `AZURE_CLIENT_ID` | for Outlook | Application registered with Microsoft |
| `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET` | for Gmail | Application registered with Google |
| `RURTER_INTERVAL` | `1440` | Minutes between two runs of `watch` |
| `RURTER_LIMIT` | `500` | Emails read by each run of `watch` |
| `RURTER_DATA_DIR` | see "Local data" | Session and history. Set by the Docker image |
| `TZ` | `Europe/Paris` | Time zone, for Docker |
| `RURTER_LOGIN_PORT` | `0` (any) | Port receiving the sign-in. Set by the Docker image |
| `RURTER_LOGIN_BIND` | `127.0.0.1` | Interface of that port. Set by the Docker image |

## Docker

Docker runs `watch --all-accounts` in the background. You still need the `.env` file described above. Sign in once for each account, for example `just docker-login --account news --mailbox gmail`.

```bash
mkdir -p config                      # put your rules-outlook.toml in it
docker compose build
docker compose run --rm -p 127.0.0.1:8765:8765 rurter login
docker compose up -d
docker compose logs -f
```

At login, open the printed address in your browser.

Other commands run the same way, for example `docker compose run --rm rurter history` or `... rurter undo`.

The session and the history live in the `rurter-data` volume, apart from those of a local run: do not run both at once. `docker compose down -v` erases them.

## Local data

The session is stored in an unencrypted file that only you can read:

- macOS: `~/Library/Application Support/rurter/tokens/`
- Linux: `~/.config/rurter/tokens/`

Every moved email (sender, subject, folder, date) is recorded in `rurter.db`, a SQLite database next to the `tokens` directory, also readable by you only.

Set `RURTER_DATA_DIR` to use another directory.

## Architecture

Hexagonal architecture, one crate per part:

| Directory | Role |
|---|---|
| `crates/domain` | Emails, categories and rules, with no dependencies |
| `crates/application` | Use cases and ports |
| `crates/adapters/oauth` | Browser sign-in |
| `crates/adapters/outlook` | Reading and filing emails through Microsoft Graph |
| `crates/adapters/gmail` | Reading and labelling emails through the Gmail API |
| `crates/adapters/token-file` | Session storage |
| `crates/adapters/store-sqlite` | History of moved emails |
| `src` | Command line |

## Development

```bash
cargo test --workspace
cargo clippy --workspace --all-targets
cargo fmt --all
```

## Privacy

`rurter` runs on your machine and sends your data nowhere else than to your mail provider. See the [privacy policy](PRIVACY.md).

## Planned

- AI classification for emails matching no rule
- Terminal user interface
