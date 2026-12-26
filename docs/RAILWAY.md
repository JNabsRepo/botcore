# Bot Core on Railway

Use Railway to run Bot Core in your own Railway account while your computer is off. A separate program, `read-page`, can check one public page every hour while the service is awake. Bot Core gets the number and checks your rule. Neither program can text, email, buy or bet.

For local setup, see [README.md](../README.md).

**Tested** on Railway, Dec. 25, 2026. In one two-hour run from the repository, Bot Core started without fixes. The start command created our bots, `read-page` read a page hourly and the bots and answers survived further deploys.

## What you get

- **A public page.** Anyone with its address can open it. Bots you create there stay in that browser. The page can’t show your terminal bots or take reports for them.
- **A place to keep your bots.** Create them in the Railway terminal. The `botcore` program saves your reports as private. Its files stay in `/root/botcore-bots` on the volume mounted at `/root`.
- **A separate reader and timer.** Every 60 minutes the timer runs `read-page` or a program you add.

[Read Bot Core’s limits](../LIMITS.md) before you start. A paid pack needs the free Bot Core download on your own computer. The free browser page can’t open it.

## What it costs

We checked the plan details on Dec. 24, 2026. They can change.

[Railway's Free plan](https://docs.railway.com/pricing/free-plan) costs $0, includes $5 of use each month and needs no card. New accounts start with a 30-day trial. After that, a Free service sleeps after 5 to 10 minutes without outbound activity. A visit wakes it, though you may see an error while it starts. Your bots stay saved.

**The timer can miss checks during sleep.** Railway’s Hobby plan keeps the service on for $5 a month.

If you sign up here and pay Railway, Railway pays Sloppy Stakes a share. New to
Railway? Use [our referral link](https://railway.com?referralCode=lqqChS).

## Put it on Railway

Get Railway's command line program. On a Mac or Linux, open Terminal and paste
this. Then close Terminal and open it again.

```sh
bash <(curl -fsSL railway.com/install.sh)
```

On Windows, install the LTS version of [Node.js](https://nodejs.org) first.
Then open the Start menu, type `cmd` and press Enter. Paste this in the
Command Prompt window that opens. It may print warnings.

```bat
npm i -g @railway/cli
```

Type every `railway` line on this page in Command Prompt too. Windows, as it
comes, may refuse them in PowerShell with “running scripts is disabled on this
system”. Railway lists
[other ways](https://docs.railway.com/cli) to install it.

To use Railway, sign in with `railway login`. Run these commands in order.

1. Create a project with `railway init`.
2. Add Bot Core from GitHub with `railway add --repo JNabsRepo/botcore`.
3. Add storage for your bots with `railway volume add --mount-path /root`.
4. Create a public address with `railway domain`.

## Make a bot there

Once you’ve set up Bot Core on Railway as shown above, run the following steps on your computer. For local setup, see [README.md](../README.md).

1. Sign in, then choose your project and the service.

   ```sh
   railway login
   railway link
   ```

2. Open a terminal inside your copy.

   ```sh
   railway ssh
   ```

   Railway asks to register an SSH key. If you don’t have one, type `ssh-keygen -t ed25519`, press Enter at each question and try again.

   You’re now typing on Railway. Use `botcore` wherever another page says `./botcore`. The commands here work the same from Windows, a Mac or Linux. Type `exit` to leave. Your bots stay on the service.

3. Make a bot.

   ```sh
   botcore --bot new snow-bot Town-Office Friday snowfall at-least 5 inches
   ```

You can type each number yourself, with `botcore --bot tell snow-bot Town-Office 6`. Or start the separate reader below.

## Let it read a web page every hour

Say the town's page shows `Friday snowfall: not measured yet`, later `Friday
snowfall: 4.5 inches (preliminary)` and in the end `Friday snowfall: 6.5 inches
(final)`.

1. Check that the site’s terms allow this. Replace the example address with your source’s own page. This preview reads the page without sending a report to your bot.

   ```sh
   read-page try snow-bot https://www.example.com/snow "Friday snowfall:" final
   ```

   The parts are your bot's name, the page's address, the words just before the
   number, and the word the page puts right after a finished number and its unit.
   Here that's `final`, without the brackets. Copy the words from the page and keep
   the quotes.

2. It prints the line it found. If that's the right line, change `try` to
   `start`. Before there's a number, it says `No number yet.` If the page has
   nothing at all after your words, it says `Nothing comes after “Friday
   snowfall:” yet. No number.` You can start then too.

   ```sh
   read-page start snow-bot https://www.example.com/snow "Friday snowfall:" final
   ```

   It reads the page now and every hour after that, and tells your bot each new
   number. A number that's already finished when you start isn't sent, because a
   page often keeps last week's until the new one is in. If it's the one you
   want, it prints the line that sends it.

3. See the answer any time. From your own computer, it's one line.

   ```sh
   railway ssh -- botcore --bot check snow-bot
   ```

   With the page above, you get no answer yet, then WAIT, then YES.

4. When you have your answer, stop it. In the `railway ssh` terminal, type this.
   Next week's Friday needs a new bot with a new name.

   ```sh
   read-page stop snow-bot
   ```

**Which numbers count?** Look for the final word just after the number and unit on the same line, with or without brackets. Other numbers are early reports. The answer stays WAIT until a final report counts. Two different final numbers give REVIEW. If the page withdraws a final number, the old answer stays.

If your words are missing, appear twice or lead to a number in the wrong unit, `read-page` sends nothing and explains why. An empty page is never 0.

**It can't tell one Friday from another.** If the page writes the date, put the
date in the words too. If it doesn't, start after last week's number is finished.

- **Does the page only ever show finished numbers?** Write `-` in place of
  `final`. Then every number counts, unless its line has words such as “so far”,
  “through 5 PM” or “preliminary”.
- **The page has to use your bot's unit.** `in` and `inches` are the same to it. It
  doesn't convert, so a page in cm needs a bot that counts cm. If the page gives
  no unit, add `-` at the end of the line.
- **Does the line it prints have words you can't see on the page?** Then don't use
  it for that page. Some pages hide words in a way it can't tell.
- **Which pages can it read?** Public pages that have the number in their text. It
  can't read a page that fills in its numbers after it opens. It never signs in.
  It reads 1,204 as one thousand two hundred and four.
- **Does the page's address have `?` or `&` in it?** Put quotes around it, or the
  terminal takes it apart.
- **How often does it read a page?** Once an hour at most, however you start it. If
  you try again sooner, it uses the copy it has and says so.
- **Point it only at your source's own page.** Every number goes in as that
  source's report. If your bot trusts Town-Office, a news page that repeats the
  number is the wrong page.
- **What does it tell the site?** It says it's a program, `read-page`. If the
  site's `robots.txt` asks programs to stay out of the page, it doesn't open it
  and says so.
- **You're responsible for following the terms of any page you point it at.**
  Check them first. It doesn't.
- For a separate way to send a message, see [Step 3 of What to build next](../LIMITS.md#what-to-build-next).

## Or add a program of your own

Use this for a number that `read-page` can't get.
[What to build next](../LIMITS.md#what-to-build-next) says what the program has to
do. The container has Python 3, curl and a shell. The timer runs one program,
`/root/feed`, so stop every `read-page` bot first.

1. Write the program. Start it with the line that says what runs it, such as
   `#!/usr/bin/env python3`. It starts in `/root` and calls `botcore`.
2. In the `railway ssh` terminal, type the `cat` line and press Enter. Paste the program and press Enter. Hold Ctrl and press D, then type the `chmod` line.

   ```sh
   cat > /root/feed
   chmod +x /root/feed
   ```

A program that fails is named in the log and runs again at its next time. One that
takes over 10 minutes is stopped. Two runs never overlap. To stop it for good,
delete `/root/feed`. To change how often it runs, set `FEED_MINUTES` on your own
computer. `read-page` still reads a page once an hour at most.

```sh
railway variable set FEED_MINUTES=120
```

Keep a key your program needs in a Railway variable, never in the file.

## If something looks wrong

- **Did the last read work?** Everything the timer did is in the log. On your own
  computer, type `railway logs`. You should see `feed: finished`.
- **Your bots are gone after a deploy.** Open `/health` on your address.
  `keeps_bots_after_a_deploy` should be `true`. If it's `false`, [add a volume](https://docs.railway.com/volumes) to the service and
  give it the mount path `/root`.
- **A bot isn't running after a restart.** Nothing is lost. Its next report
  starts it again.
- **`/health` says `"ok":false`.** The home folder can't be written to.
  Check the free space on the volume. The Free plan includes 0.5 GB.
- **Nobody can add a report over the web.** The address only shows the page,
  `/limits` and `/health`.
