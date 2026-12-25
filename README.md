# rurter

A command line mail sorter written in Rust. It files your inbox into folders, based on rules you write.

Only Outlook and Hotmail are supported for now.

## Requirements

- A recent stable [Rust](https://rustup.rs) (built with 1.96)
- macOS or Linux (the project does not build on Windows yet)
- An Outlook or Hotmail account
- An application registered with Microsoft (see below)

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

## Commands

| Command | What it does | Changes the mailbox |
|---|---|---|
| `login` | Connects your mailbox | No |
| `list` | Shows the latest emails and their category | No |
| `senders` | Shows the most frequent senders | No |
| `history` | Shows the latest moved emails | No |
| `undo --dry-run` | Shows what `undo` would bring back | No |
| `undo` | Moves the emails of the last sort back to the inbox | Yes |
| `sort --dry-run` | Shows the folders to create and the emails to move | No |
| `sort` | Creates the folders and moves the emails, **without asking** | Yes |
| `watch` | Runs `sort` again and again, every 24 hours | Yes |

Run each one with `cargo run -- <command>`. Use `--help` to see its options, such as `--limit` for the number of emails read.

The command output is in French for now.

To get started:

```bash
cargo run -- senders
cargo run -- sort --dry-run
cargo run -- sort --limit 10
```

## Rules

Rules are read from `rules.toml` in the current directory, or else in the `rurter` configuration directory. `--rules` picks another file. The file is not versioned, since it contains your senders.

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

- A rule has exactly one criterion: `sender`, `domain` (subdomains included) or `subject_contains`.
- The first matching rule wins.
- Each category becomes a top-level folder.
- `Indésirables` is a reserved name: those emails go to the junk folder.
- Emails matching no rule stay in the inbox.

No email is ever deleted. `undo` brings back the last sort; run it again for the one before. Fix your rules afterwards, or the next sort will move the same emails again. Folders created by `rurter` are kept.

## Continuous sorting

```bash
cargo run -- watch                  # every 24 hours
cargo run -- watch --interval 60    # in minutes
```

`watch` reads the latest 500 emails of the inbox (`--limit`). It sorts at once, then at every interval, until you press `Ctrl+C` or send `SIGTERM`. It finishes the sort in progress before stopping. Rules are read again each time, so you can edit them without restarting. A failed run is reported and retried 15 minutes later; only a lost session stops it.

It only runs while the program is open and the computer awake.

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
| `crates/adapters/token-file` | Session storage |
| `crates/adapters/store-sqlite` | History of moved emails |
| `src` | Command line |

## Development

```bash
cargo test --workspace
cargo clippy --workspace --all-targets
cargo fmt --all
```

## Planned

- AI classification for emails matching no rule
- Docker image
- Gmail
- Terminal user interface
