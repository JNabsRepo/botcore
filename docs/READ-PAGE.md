# Let it read a web page every hour

**`read-page` reads the page. Bot Core checks the number.** The download includes both programs. Once an hour, `read-page` reads one number from one public page and passes it to your bot. Bot Core never opens the page.

Neither program can text, email, buy or bet. To add a separate message, see [Step 3 of What to build next](../LIMITS.md#what-to-build-next).

**Keep the reader’s window open and your computer awake.** It pauses during sleep and checks again when the computer wakes. A phone or chat can’t keep the reader running. To use another computer while yours is off, see [Bot Core on Railway](RAILWAY.md).

**Tested** on Linux and with the Windows program on Wine, which runs Windows programs on Linux. The Windows and Mac programs are unsigned. If you see a warning, leave your computer’s protection on.

## Before you start

Set up Bot Core for your computer with [README.md](../README.md), as far as
`./botcore --version`. Stay in that window. `read-page` is in the same folder as
`botcore`, and it needs to stay there.

**On Windows, type `.\read-page.exe` for `./read-page` and `.\botcore.exe` for
`./botcore`.** The rest of each line is the same.

**How to open another window there.** You'll need a second one later.

- On Windows, open the folder, click its address bar, type `powershell` and press
  Enter.
- On Linux, open a terminal and type `cd ~/bot-core`.
- On a Mac, open Terminal and type `cd ~/bot-core/mac`.

That's where the `git clone` line put it. If you unpacked a ZIP on Linux or a Mac,
type `cd` and a space, drag the folder into the window and press Enter. On a Mac,
drag the folder named `mac` that's inside it.

**Keep your computer awake while plugged in.** Note your current setting so you can change it back afterward.

- **Windows 11.** Open **Start**, **Settings**, **System**, **Power & battery**, then **Screen, sleep, & hibernate timeouts**. Under **Make my device sleep after**, change the time for when it’s plugged in.
- **Mac laptop.** Open the Apple menu, **System Settings**, **Battery**, then **Options**. Turn on **Prevent automatic sleeping on power adapter when the display is off**.
- **Mac desktop.** Open the Apple menu, **System Settings**, then **Energy**. Turn on **Prevent automatic sleeping when the display is off**.

**Make a bot.** Start with this example.

```sh
./botcore --bot new snow-bot Town-Office Friday snowfall at-least 5 inches
```

## Start it

Suppose the town’s page shows `Friday snowfall: not measured yet`, later `Friday
snowfall: 4.5 inches (preliminary)` and in the end `Friday snowfall: 6.5 inches
(final)`.

1. **Preview the line.** Replace the example address with your source’s own public page. Check its terms first. This command reads the page without telling your bot.

   ```sh
   ./read-page try snow-bot https://www.example.com/snow "Friday snowfall:" final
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
   ./read-page start snow-bot https://www.example.com/snow "Friday snowfall:" final
   ```

   **Leave this window open.** It reads the page now and every hour after that,
   and tells your bot each new number. A number that's already finished when you
   start isn't sent, because a page often keeps last week's until the new one is
   in. If it's the one you want, it prints the line that sends it. Type that in a
   second window.

   In an older Windows window, clicking inside can pause the reader. If its title starts with `Select`, press Esc.

3. See the answer any time. Open a second window in the folder and type this.

   ```sh
   ./botcore --bot check snow-bot
   ```

   With the page above, you get no answer yet, then WAIT, then YES.

4. **Stop the reader** from the second window. The reader in the first window ends by itself. Restore your sleep setting. For another Friday, make a new bot with a new name.

   ```sh
   ./read-page stop snow-bot
   ```

**Closed the window, or restarted the computer?** It remembers. Open a window in
the folder and type this to carry on.

```sh
./read-page watch
```

One window reads every page you've started. To see them, type `./read-page list`.

## What to know

**Which numbers count?** The final word must follow the number and unit on the same line, with or without brackets. Other numbers go in as early reports. Without a final report you see WAIT. Conflicting final reports give REVIEW. If the page withdraws a final number, the old answer stays.

If the words are missing, appear twice or lead to a number in the wrong unit, `read-page` sends nothing and explains why. An empty page is never 0.

**What was last night’s high in Central Park?** Read the hourly table on the [National Weather Service page](https://tgftp.nws.noaa.gov/weather/current/KNYC.html). It covers the past 24 hours in Eastern time, with UTC beside it. Find last night’s rows and compare their temperatures yourself. The highest hourly reading can be lower than the official high for the day. For the official daily high, use the daily climate report.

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

## If something looks wrong

- **`It tries again in five minutes`.** The site didn't answer, or your computer has
  no internet yet, as it often doesn't when it has just woken. It tries five more
  times, then waits an hour.
- **`exec format error` on a Mac.** You're in the folder with the Linux programs.
  Type `cd mac`, then try again.
- **`botcore didn't start`.** `read-page` can't find Bot Core. Put it back in the
  folder that has `botcore` in it, and run it there.
- **`curl didn't start`.** It opens pages with `curl`. Windows 10 and 11 and Macs
  come with it. On Ubuntu, run `sudo apt install -y curl`.
- **`Permission denied`.** Run `chmod +x read-page`, then try again.
- **A Mac says it can't verify `read-page`.** It says so about any program Apple
  hasn’t checked. Leave protection on. [README.md](../README.md#set-it-up-on-linux-or-a-mac) says what
  you can do.
