# A link to the daemon that reconnects: design

Item 21 of the [candidates](../../candidates.md). Both windows (`tavo-gui/src/session/ipc.rs`,
`pcpanel-gui/src/session/ipc/`) have a thread that connects to the daemon, follows its events, sends requests and connects again after a
loss. Each has fixes that the other lacks. `beals_ipc::link` is the union of the fixes, without GPUI.

## The interface

```rust
let (link, mut updates) = Link::open(connector)?;        // a thread with a runtime of its own
let done = link.change(async move |client| client.config_edit(edit).await); // sent now; await it or not
while let Some(update) = updates.next().await { /* Connecting, Connected, Down(why), Subscribed, Event(e) */ }
link.connect(Reach::Start);                              // the user's "Start", "Restart" or "Check again"
link.close().await;                                      // the last changes are done first
```

- **`Connector`** is the app's part: `connect(reach) -> Result<Client, Down>` and `subscribe(&client)`. Optional: `CHANGE_LIMIT` and
  `revision(&event)`. How a daemon is started, stopped and named stays in the app, with `beals-daemon`. `link::check` does the
  protocol check with a time limit, which neither window has: a hung daemon kept them at "connecting" for a minute.
- **A call is a closure** that gets the client, not a value of an app's `Request` type. So the library needs no type of the app's, a reply
  has its own type, and what tavo does after a change (read the state again, then answer) is written in the closure.
- **`Down`** says why there is no connection: `NotRunning`, `Lost`, `NotAnswering`, `Incompatible`, `Failed(text)`. The words that the user
  reads, and the buttons, are the app's.

## The rules

1. The first attempt may start the daemon, and so may one that was asked for. After a loss it only connects, every second.
2. The first and an asked-for attempt always tell their result. A background one tells only what is news: never the same reason twice, and not
   "not running" after a failed start, which would replace the reason that helps. After an attempt that only connected, it is told.
3. Changes go one at a time, in the order they were asked for. Reads go beside them, eight at once. With a change and a
   ping that is ten calls, and the daemon has to run as many at once for a connection (`Hooks::calls_per_connection`, 16 by default) for
   the ping to get through. With fewer, it can look hung during a call of over 10 s.
4. Without a connection a call fails with `Offline`, and nothing is kept for later. After a loss `Down` is told first, then what was under way
   fails with `Lost` (it may have been done), and what was still queued with `Offline` (it was not).
5. When no answer comes for 5 s, the daemon is pinged. No pong for 5 s more is `NotAnswering`, and what was under way fails with
   `NoAnswer`. A slow call of a daemon that does answer is waited for, unless `CHANGE_LIMIT` ends it. The daemon may still be at a change
   that was given up, and such changes can take every call it runs at once. So after one, the link tells `Lost` instead and connects anew,
   which ends them. That attempt has its own limits and says `NotAnswering` if the daemon does hang.
6. When the daemon ends the subscription (a lag), it is renewed, and `Subscribed` says that everything known is old. At most once a second.
   The renewal has the 5 s of the first subscription. After that it is `NotAnswering`, or `Lost` as in rule 5, and a refusal is `Failed`.
7. **An answer comes after the events that came before it.** Answers travel in the same queue as the updates, and `updates.next()`
   delivers them. With `change_at_revision`, an answer also waits for the event that has its revision, because a daemon may write the two in
   either order.
8. `close` ends the link once every change asked for before it is done. PCPanel-rs dropped them.

The price of rule 7: an answer never comes to code that awaits it in the loop that calls `updates.next()`. Await calls in another task.
The other way, a channel per answer, gives no order between two channels.

## Trays

A tray decides differently: it restarts a crashed daemon and gives up after three crashes. That is `beals_daemon::Supervisor`, which hands the
tray a client, and the tray runs a short loop of its own. What was missing there is the renewed subscription: `link::Events`, which `Link`
uses too. A tray doesn't use `Link`: two policies for starting would be in each other's way.

## What each app keeps, and how it would move

**PCPanel-rs.** Keeps `translate.rs` and its session. `connect` maps `Reach` to its `connect_or_start` and `stop_daemon`; `revision` is that of
`Event::State`; `CHANGE_LIMIT` is 5 s. `Request::Query` and `SubmitReport` become `read`, the others `change_at_revision` or `change`. The panel
test's closure returns its `Subscription`, which the session holds. `order.rs`, `run`, `serve`, `Unreachable` and the pending map of `client.rs`
go. The window's quit awaits `close`. New for the user: a daemon that hangs is noticed.

**tavo.** Keeps `Mirror`, on the window's side: events mark parts of it as old, and one `read` at a time fetches them. A change's
closure makes the call and then reads what it may have changed, so its answer brings the new state along. The window shows
"connected" after the first such read, as today. `Reach::Connect` is "Check again". Autostart isn't a call to the daemon and stays apart. `run`,
`serve`, `watched`, `part`, `give_up` and the pending map go. This is a rewrite of about 400 lines, not a swap. Different for the
user: an incompatible daemon is looked at again every second, quietly, so the window comes back by itself once it was replaced. `Lost` and
`NotRunning` are both "stopped" there: ignore the second.

**The trays.** Both take `Events` for their loops; PCPanel-rs's takes `Supervisor` as well.

## Left out

- Events that this build can't read are skipped with a warning, as tavo does. PCPanel-rs closed the connection, and met the same event again.
- `connect` during a connection does nothing: neither window offers it.
- The retry pause is fixed at 1 s (PCPanel-rs has 3 s): nobody sees it.
