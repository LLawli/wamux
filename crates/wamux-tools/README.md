# wamux-tools

Development and validation binaries for wamux: pairing, end-to-end checks and live probes. They are
not shipped and not part of the daemon. Every one reaches the daemon through the shared library
(`wamux_tools`), reads its configuration from the environment, prints one line per check and exits
with a real exit code.

## Environment contract

Every variable is validated before a socket or a database is opened, so a missing one fails at once
and names itself on stderr.

| Variable | Meaning |
|---|---|
| `WAMUX_SOCKET_PATH` | The daemon's Unix socket. Default `$HOME/.local/state/wamux/wamux.sock`. |
| `WAMUX_REF` | The `external_ref` of the account the binary acts as. Required, no default (not for `bench_client`, which connects every account). |
| `WAMUX_PEER_REF` | A second account. Required by `chat_state_live`, optional for `send_echo_live`. |
| `WAMUX_LIVE_DEST` | The one chat a binary may write to. Required by every binary that sends to someone else (for `call_player_live`, the only caller it answers). Spelled `<digits>@s.whatsapp.net` (or `@lid`, `@g.us`); the legacy server spelling is refused, and so is the connected account's own number. |
| `WAMUX_DELIVERY_SECS` | How long a send waits for its `delivered` receipt. Default 30. |
| `DATABASE_URL` | Postgres for the in-process binaries (`pair_cli`, `pair_backfill`, `stress_live`). Default the dev database on port 5433. |

Positional arguments left on a binary are only bin-specific ones (seconds, counts, a chat, a kind).

## What a result means

Each check is printed as it is recorded, then a `summary: N pass, M accepted, K fail` line.

- `[PASS]`: a returned value was asserted. For a send to someone else that means the fan-out reached
  the recipient's phone AND a `delivered` (or later `read` / `played`) receipt for the message id
  arrived within `WAMUX_DELIVERY_SECS`. The server ack alone never counts. A reaction, an edit and a
  revoke pass on the fan-out reaching the phone (their receipts are not awaited).
- `[ACCEPTED]`: an RPC that answers with nothing (Empty), or a note to self, answered Ok. A
  self-chat has no receipt and no fan-out, so it can only ever be accepted.
- `[FAIL]`: anything else.

The exit code is zero only with no `fail` and at least one `pass`: a run of only accepted calls, or
of nothing, proved nothing and exits non-zero.

## Binaries

### backfill

- **Needs:** the daemon, with `WAMUX_REF` paired.
- **Env:** `WAMUX_REF`, `WAMUX_SOCKET_PATH`. Arguments: `[chat_jid] [count] [watch_secs]`.
- **Proves:** that FetchMessageHistory returns a session id and that a HistorySyncEvent answering that session arrives.
- **Writes to WhatsApp:** nothing visible; it asks the phone for older messages of a chat.

### bench_client

- **Needs:** the daemon, with accounts to connect.
- **Env:** `WAMUX_SOCKET_PATH`. No `WAMUX_REF`: it connects every account.
- **Proves:** nothing; it is a benchmark that holds an all-accounts subscription for the wamux-vs-wacli memory comparison, runs until Ctrl+C and keeps its own tally. It exits non-zero if the stream errors or the daemon closes it.
- **Writes to WhatsApp:** nothing (it connects the accounts).

### call_player_live

- **Needs:** the daemon, `WAMUX_REF` paired, `ffmpeg` on PATH, and a person on `WAMUX_LIVE_DEST` who calls the account (a 1:1 call or a group invite).
- **Env:** `WAMUX_REF`, `WAMUX_LIVE_DEST` (the only caller answered), `WAMUX_CALL_MEDIA` (the file played into the call, looped; it needs a video track for video), `WAMUX_CALL_VIDEO=1` (answer a video call with video, and accept the caller's request to add it), `WAMUX_CALL_GRACE_SECS` (default 300), `WAMUX_CALL_REATTACH_SECS` (drop the stream once after this long and reattach), `WAMUX_CALL_REATTACH_PAUSE_SECS` (default 5), `WAMUX_SOCKET_PATH`.
- **Group calls:** the audio is encoded in the shape `attached.audio_format` names (Opus in MLow's framing for a group). With `WAMUX_CALL_VIDEO=1`, a camera coming on in the group makes it send `start_video` about 2 s later, and a refused one is retried on the next such event.
- **Proves:** issue #304: AcceptCall answers the ringing offer (accepted) and audio frames arrive on CallMedia (pass). Events and frame counts are printed. Whether the file is heard and seen is for the person on the phone to say.
- **Writes to WhatsApp:** it answers the call from `WAMUX_LIVE_DEST` and sends it media. No message.

### chat_state_live

- **Needs:** the daemon, with two paired accounts on different numbers.
- **Env:** `WAMUX_REF` (types), `WAMUX_PEER_REF` (watches), `WAMUX_LIVE_GROUP` (optional existing group), `WAMUX_SOCKET_PATH`. Argument: `[seconds]`.
- **Proves:** issue #24: a chat state names the conversation it happened in (group vs direct differ in `chat`) and carries no `online` value.
- **Writes to WhatsApp:** a group between your own two accounts (unless `WAMUX_LIVE_GROUP` is set) and three typing indicators. No message.

### commit_bench

- **Needs:** a database to write to, and no daemon: it opens the store itself (`sqlite://`, `postgres://`, or `turso://` when built with `--features turso`). Run it on a real disk: on tmpfs it refuses unless `WAMUX_BENCH_ALLOW_TMPFS=1`, and then the report carries a warning.
- **Env:** `WAMUX_BENCH_ALLOW_TMPFS=1` (optional). Arguments: `<database_url> [accounts=10] [writes=30] [batch_cap]`; `batch_cap` applies to `sqlite://` and to `turso://` (the latter needs the `turso` feature); a cap of 1 is the serial baseline, one COMMIT per write. Use a new store: the accounts are created by the run.
- **Proves:** nothing; it is a benchmark (#172). N accounts each write M sessions at once, every write waiting for its own commit, and it prints writes per second, p50/p99 latency of a write and jobs per commit. It exits 2 on a bad argument and 1 on a refusal or a failure.
- **Writes to WhatsApp:** nothing; it writes only to the store it is given.

### e2e_all

- **Needs:** the daemon, `WAMUX_REF` paired and connected.
- **Env:** `WAMUX_REF`, `WAMUX_LIVE_DEST`, `WAMUX_DELIVERY_SECS`, `WAMUX_E2E_INBOUND=1` (opt in to the 60 second window where the person at `WAMUX_LIVE_DEST` sends the account a text and an image, then DownloadMedia; only direct messages from `WAMUX_LIVE_DEST` count, other chats are ignored), `WAMUX_SOCKET_PATH`.
- **Proves:** the non-destructive API surface: metrics, the create/list/status/delete lifecycle of a throwaway account, contact and group reads, and a text and an image that reach the destination and are delivered. A failed connect ends the run before anything is sent.
- **Writes to WhatsApp:** to `WAMUX_LIVE_DEST` a text, a reaction, an edit, an image, a presence and a revoke of the text. The `e2e-tmp-*` account lives only in the daemon's store.

### e2e_destructive

- **Needs:** the daemon, `WAMUX_REF` paired. Refuses to run unless `WAMUX_E2E_DESTRUCTIVE` is exactly `yes`.
- **Env:** `WAMUX_REF`, `WAMUX_LIVE_DEST` (the group member), `WAMUX_E2E_DESTRUCTIVE=yes`, `WAMUX_SOCKET_PATH`.
- **Proves:** push name and profile picture can be set and restored (read back), and a new group can be created with the destination, renamed, described, given and revoked an invite link, have its member promoted, demoted and removed, and be left. Logout and DeleteAccount are not here: see `logout_e2e`.
- **Writes to WhatsApp:** it changes the account's push name and profile picture (then restores them) and creates a group that includes `WAMUX_LIVE_DEST`.

### interactive_reply_live

- **Needs:** the daemon, `WAMUX_REF` paired, and a business bot that sends buttons, lists or templates.
- **Env:** `WAMUX_REF`, `WAMUX_REPLY` (the choice to pick; read-only when unset), `WAMUX_LIVE_DEST` (required only when `WAMUX_REPLY` is set), `WAMUX_DELIVERY_SECS`, `WAMUX_SOCKET_PATH`. Argument: `[seconds]`.
- **Proves:** issue #28: an offer is decoded and, when a reply is requested, that the reply reached the bot's phone and was delivered. The bot's next message is the human proof.
- **Writes to WhatsApp:** with `WAMUX_REPLY` set, one interactive reply to `WAMUX_LIVE_DEST`; otherwise nothing.

### logout_e2e

- **Needs:** the daemon, `WAMUX_REF` paired.
- **Env:** `WAMUX_REF`, `WAMUX_SOCKET_PATH`.
- **Proves:** Logout unlinks the device and the account reports LOGGED_OUT as soon as the RPC returns. The row and keys are kept, but it cannot pair again: only DeleteAccount and CreateAccount can, and passing the same external_ref keeps the edge's key (see #255).
- **Writes to WhatsApp:** it unlinks the device from the phone's linked-devices list. Destructive: to use the number again you must DeleteAccount, CreateAccount and pair anew.

### newsletter_history_live

- **Needs:** the daemon, `WAMUX_REF` paired and following at least one channel.
- **Env:** `WAMUX_REF`, `WAMUX_CHANNEL` (one `@newsletter` jid; default every subscribed channel), `WAMUX_SOCKET_PATH`. Argument: `[count]`.
- **Proves:** issue #26: pages arrive and project, `before` paginates strictly older, `count = 0` is refused, and a poll row's vote hashes match its options.
- **Writes to WhatsApp:** nothing; every call is a read.

### pair_backfill

- **Needs:** Postgres (in process, no daemon) and a phone to scan the QR.
- **Env:** `WAMUX_REF`, `DATABASE_URL`. Argument: `[watch_secs]`.
- **Proves:** a fresh QR pairing with backfill on emits the InitialBootstrap history dump (at least one HistorySyncEvent).
- **Writes to WhatsApp:** it links a new device to the phone; no message.

### pair_cli

- **Needs:** Postgres (in process, no daemon) and a phone.
- **Env:** `WAMUX_REF`, `DATABASE_URL`. Argument: `qr` or the international digits for a pair code (requested once, never retried).
- **Proves:** pairing completes with a jid. The self-message is sent after the post-pairing reconnect and is only accepted (a self-chat has no receipt). If the reconnect does not come in time the message is skipped, not failed.
- **Writes to WhatsApp:** it links a device and sends one note to your own number.

### pair_socket

- **Needs:** the daemon and a phone to scan the QR.
- **Env:** `WAMUX_REF`, `WAMUX_SOCKET_PATH`.
- **Proves:** pairing through the socket completes with a jid. The self-message is sent after the post-pairing reconnect and is only accepted. If the reconnect does not come in time the message is skipped, not failed.
- **Writes to WhatsApp:** it links a device and sends one note to your own number.

### poll_live

- **Needs:** the daemon, `WAMUX_REF` paired, and a person on the destination phone who votes.
- **Env:** `WAMUX_REF`, `WAMUX_LIVE_DEST`, `WAMUX_POLL_EXPECT` (the option the person votes for), `WAMUX_DELIVERY_SECS`, `WAMUX_SOCKET_PATH`. Argument: `[seconds]`.
- **Proves:** issue #13: the poll and this account's two votes are delivered, and the tally of the phone's vote has `undecryptable=0` and names the expected option.
- **Writes to WhatsApp:** to `WAMUX_LIVE_DEST` one poll and two poll votes.

### proto_schema

- **Needs:** nothing: no daemon, no database, no account. It reads the descriptor compiled into the binary.
- **Env:** none. No arguments; the schema goes to stdout.
- **Proves:** nothing; it is a generator (#280). It prints the `wamux.v1` contract (services, methods with their streaming flags, messages, enums and the proto comments) as the JSON the client snippet page under `site/` reads. `scripts/ci.sh` fails when `site/schema.json` differs from its output; regenerate with `cargo run -p wamux-tools --bin proto_schema > site/schema.json`.
- **Writes to WhatsApp:** nothing.

### read_receipt_live

- **Needs:** the daemon, `WAMUX_REF` paired, and a person on the destination phone who replies.
- **Env:** `WAMUX_REF`, `WAMUX_LIVE_DEST`, `WAMUX_DELIVERY_SECS`, `WAMUX_SOCKET_PATH`. Argument: `[seconds]`.
- **Proves:** issue #20: the prompt is delivered and the reply arrives. MarkRead and MarkChatRead answer Empty, so they are accepted; look at the other phone for blue ticks and at this account's own app for the badge.
- **Writes to WhatsApp:** to `WAMUX_LIVE_DEST` one text, then a read receipt for the reply and an app-state read mark.

### recv_media

- **Needs:** the daemon, `WAMUX_REF` paired, and a person who sends an image or other media.
- **Env:** `WAMUX_REF`, `WAMUX_SOCKET_PATH`. Argument: `[seconds]`.
- **Proves:** DownloadMedia streams more than zero bytes for an inbound media message.
- **Writes to WhatsApp:** nothing.

### send_echo_live

- **Needs:** the daemon, `WAMUX_REF` paired; optionally a second paired account.
- **Env:** `WAMUX_REF`, `WAMUX_LIVE_DEST`, `WAMUX_PEER_REF` (optional), `WAMUX_DELIVERY_SECS`, `WAMUX_SOCKET_PATH`. Argument: `[seconds]`.
- **Proves:** issue #22: the text is delivered and a subscription that made no call sees the send (and, with a peer, the peer sees it under the same id).
- **Writes to WhatsApp:** to `WAMUX_LIVE_DEST` one text.

### send_types

- **Needs:** the daemon, `WAMUX_REF` paired, internet for the sample files (an OGG/Opus file for `ptt`).
- **Env:** `WAMUX_REF`, `WAMUX_LIVE_DEST`, `WAMUX_DELIVERY_SECS`, `WAMUX_PTT_FILE`, `WAMUX_PTT_SECS`, `WAMUX_SOCKET_PATH`. Argument: `[all|video|audio|sticker|ptt]` (`all` excludes `ptt`).
- **Proves:** video, audio, sticker and voice note each reach the destination's phone and are delivered.
- **Writes to WhatsApp:** to `WAMUX_LIVE_DEST` one message per selected kind.

### set_pfp

- **Needs:** the daemon, `WAMUX_REF` paired.
- **Env:** `WAMUX_REF`, `WAMUX_SOCKET_PATH`.
- **Proves:** SetProfilePicture changes the picture as read back, and the restore is itself a recorded check.
- **Writes to WhatsApp:** it replaces the account's profile picture with a test image, then restores (or removes) it.

### store_decode_audit

- **Needs:** a COPY of an unsealed store and no daemon on it: `sqlite3 wamux.db ".backup copy.db"`, or a Postgres database. It opens SQLite read-only. A sealed store (a store key is set) reads as all failures.
- **Env:** none. Argument: `<sqlite://path | postgres://...>`.
- **Proves:** every stored device, session, sender-key, prekey, signed-prekey and identity blob decodes with the pinned whatsapp-rust, the way a restart reads them. Run it before a bump ships. Prints per-table counts and each distinct error, never a key or an address; exits 1 when a blob fails, 2 when the store cannot be read.
- **Writes to WhatsApp:** nothing, and nothing to the store.

### stress_live

- **Needs:** Postgres, a paired real account, and the `stress` feature (`cargo run --features stress --bin stress_live`). Not built by default.
- **Env:** `WAMUX_REF`, `WAMUX_LIVE_DEST`, `DATABASE_URL`. Arguments: `[n_fakes] [probes_per_phase]`.
- **Proves:** the real account's delivery-receipt round trip, with and without N fake connections held against the local mock; a probe with no receipt in 30 seconds fails.
- **Writes to WhatsApp:** to `WAMUX_LIVE_DEST` one probe text per probe (2 phases). The fakes never leave the machine.
