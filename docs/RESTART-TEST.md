# Three alerts. Four arrivals.

The receiver got the third alert. Its reply never reached the bot.

We stopped the bot while it was waiting. When it restarted, it sent the third alert again. The receiver counted four arrivals. The last two carried the same event ID.

## Run it yourself

You’ll need Python 3.9 or newer. Once you’ve downloaded the kit, the test runs on your computer. You don’t need a key.

```
curl -LO https://sloppystakes.co/edge/tested/fixtures/alert-exactly-once-v1.zip
unzip alert-exactly-once-v1.zip
cd alert-exactly-once-v1
python3 run.py --profile local-persistent
```

## What you’ll see

```
local-persistent: partial (expected partial)
```

A pass means each alert arrived once. Partial means an alert arrived again with the same ID. Look for `e3` in `out/local-persistent/run.log`.

Run `python3 test_retry.py` to check a receiver that remembers IDs it’s already handled. The message can arrive twice and have just one effect.

## What fails

In our local simulations, wiping the disk made all three alerts repeat. When the host slept through the third alert, that alert never arrived.

## What we tested

On December 12, 2026, we ran `alert-exactly-once` v1 locally with the free Kalshi price alert v2, a Python program separate from Bot Core. On December 25, 2026, we saw the same repeat on Railway’s Hobby plan with a storage volume.

To see how a receiver handles the repeat, run `python3 starter.py` in the [offline example](../examples/offline-alert-starter-v1) folder (v1.0.1). At step 7 the reply disappears. At step 8 the same ID comes back. Open `out/inbox.json`. You’ll find `event-1` and `event-2` once each.

You can also [try Bot Core’s free rule checker](https://sloppystakes.co/edge/bot-core/try) in your browser if you’re 18 or older.

Did you get a different result? [Tell us what happened](../../../issues).
