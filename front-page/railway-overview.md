# Deploy and Host Bot Core on Railway

Give Bot Core a rule and the reports you have. It answers YES, NO, WAIT or REVIEW and shows which reports counted. This free Rust program is for adults 18 and over. It fetches nothing on its own, never connects to a venue and never trades.

## About Hosting Bot Core

Try a rule free [in your browser](https://sloppystakes.co/edge/bot-core/try) or [download Bot Core free (ZIP)]({{address}}/archive/refs/heads/main.zip). A pack needs the download on your own computer. The browser page can’t open packs.

**Sponsored** If you pay Railway to run this template, Railway pays Sloppy Stakes a share.

Use Railway to run a bot in your account while your computer is off. Railway’s Free plan can put the service to sleep after 5 to 10 minutes without outbound activity. Don’t rely on the timer while the service sleeps. We checked these plan details on Dec. 24, 2026. They can change.

The template starts one service with a volume at `/root`. Open a terminal with `railway ssh` and create the bot there, even if you’ve already made one in your browser. The files go in `/root/botcore-bots`.

## Common Use Cases

- Turn a question about a number into a rule. Change one report and check what changed the answer.
- Use the separate `read-page` program to read one number from a public page and pass it to a bot.
- Look back at which reports counted and which the bot set aside.

## Dependencies for Bot Core Hosting

- Mount one volume at `/root` to keep your bots between deploys.
- The template includes curl for `read-page` and Python 3 for programs you add. Bot Core itself needs neither.

### Deployment Dependencies

- [Read Bot Core’s limits before you start]({{address}}/blob/main/LIMITS.md)
- [Set up Bot Core on Railway]({{address}}/blob/main/docs/RAILWAY.md)
- [Get Railway’s command line program](https://docs.railway.com/cli)

### Implementation Details

- Anyone with the service address can open the page at `/`. The limits are at `/limits` and the health check is at `/health`. An assistant should read `/limits` first. No public route accepts reports or shows bots you made in a terminal.
- Use a page whose terms allow this use. `read-page` follows `robots.txt`, never signs in and reads a page at most once an hour.
- The timer runs `/root/feed` every 60 minutes by default. Set `FEED_MINUTES` to a whole number from 1 to 10080 to change the interval. You can use that timer for your own program. The hourly limit for `read-page` still applies.

### Why Deploy Bot Core on Railway?

Your bot can keep running after you close your laptop. The volume keeps its records between deploys.

**Tested · Repository deployment, Dec. 25, 2026.** In one two-hour run, Bot Core started without fixes. The start command created our bots. The separate `read-page` program read a page hourly. The bots and their answers were still there after further deploys.
