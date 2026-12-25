# Privacy policy

`rurter` is a command line mail sorter that runs on your own machine. There is no `rurter` server: the author receives none of your data.

## What it accesses

With your permission, `rurter` reads the sender and subject of your emails, creates folders or labels, and moves emails between them. It never permanently deletes an email.

- Gmail: the `gmail.modify` scope, used only for the features above.
- Outlook and Hotmail: the `Mail.ReadWrite` permission.

## Where your data goes

`rurter` only talks to Google and Microsoft, to sign you in and to manage your mailbox. No analytics, no advertising, no sharing with third parties, no AI training.

## What it stores

Everything stays on your machine, or in the Docker volume if you use Docker:

- your sign-in session (access and refresh tokens), in an unencrypted file readable only by you;
- a history of moved emails (message identifier, sender, subject, folder, date), used by `history` and `undo`;
- your sorting rules, in files you write.

## Deleting your data

Delete the `rurter` data directory (see "Local data" in the [README](README.md)), or run `docker compose down -v` with Docker.

To revoke access:

- Google: <https://myaccount.google.com/permissions>
- Microsoft: <https://account.live.com/consent/Manage>

## Google API Services

The use of information received from Google APIs by `rurter` adheres to the [Google API Services User Data Policy](https://developers.google.com/terms/api-services-user-data-policy), including the Limited Use requirements.

## Contact

Open an issue on the [GitHub repository](https://github.com/Yannstj/rurter/issues).
