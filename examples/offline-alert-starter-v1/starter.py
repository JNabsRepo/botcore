"""Sloppy Stakes offline starter. MIT. Fictional integer-cent quotes only."""
import json
from pathlib import Path
import sqlite3
from tempfile import TemporaryDirectory


def arm(db, tick, threshold, max_age):
    if tick.get("disconnect"):
        return "disconnected"
    price = tick["price_cents"]
    age = tick["read_s"] - tick["quoted_s"]
    if age < 0 or age > max_age:
        return "stale"
    if type(price) != int or not 0 <= price <= 100:
        return "invalid"
    if price < threshold:
        db.execute("UPDATE sender SET high=0, pending=NULL")
        return "below"
    high, pending, seq = db.execute("SELECT * FROM sender").fetchone()
    if high and not pending:
        return "still_high"
    if not pending:
        pending = "event-" + str(seq + 1)
        db.execute("UPDATE sender SET high=1, pending=?, seq=seq+1", (pending,))
    return pending


def receive(path, event):
    """One committed row is the entire local effect, including after restart."""
    db = sqlite3.connect(path)
    try:
        with db:
            db.execute("CREATE TABLE IF NOT EXISTS inbox(id TEXT PRIMARY KEY)")
            written = db.execute("INSERT OR IGNORE INTO inbox VALUES(?)", (event,)).rowcount
        return "applied" if written else "repeat_ignored"
    finally:
        db.close()


def run(config):
    with TemporaryDirectory() as root:
        sender = Path(root) / "sender.db"
        receiver = Path(root) / "receiver.db"
        trace = []
        for tick in config["ticks"]:
            # Reopening on each check models a new process with the same disk.
            db = sqlite3.connect(sender)
            try:
                with db:
                    db.execute("CREATE TABLE IF NOT EXISTS sender(high INTEGER, pending TEXT, seq INTEGER)")
                    if not db.execute("SELECT 1 FROM sender").fetchone():
                        db.execute("INSERT INTO sender VALUES(0, NULL, 0)")
                    step = arm(db, tick, config["threshold_cents"], config["max_age_s"])
                if step.startswith("event-"):
                    outcome = receive(receiver, step)
                    trace.append([step, outcome])
                    if tick.get("lose_reply"):
                        continue
                    with db:
                        db.execute("UPDATE sender SET pending=NULL")
                else:
                    trace.append([None, step])
            finally:
                db.close()
        return trace


if __name__ == "__main__":
    from verify import check
    check(run)
