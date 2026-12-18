# Store trait defaults

The wacore store traits (`wacore/src/store/traits.rs`) give some methods a
default body. A backend that leaves one on its default gets the behaviour
written there, which is not always what the trait doc asks of a real backend.
This table records, for every such method, whether the wamux engine families
(today `sql`, one implementation for Postgres and SQLite, #65) override it, and
why a default that stays is right for a relay.

`scripts/check-store-defaults.py` holds the table to the code, in CI: every
default the pinned wacore declares must have a row, every row must name a
default that still exists, and `override` must mean that every family
implements the method while `default` means that none does. A
`whatsapp-rust` bump that adds a default fails there until it is classified
here.

Decided in #93 (2026-10-02) against wacore at `6f07e3ab`. The throughput
overrides landed in #104 (2026-10-03), after the storage rewrite (#65).

| Method | Trait | Decision | Why |
|---|---|---|---|
| `put_identities_batch` | SignalStore | override | One transaction per batch (#104): one connection and one commit instead of one per row, and all-or-nothing, which the flush already assumes (it clears `dirty` only after the whole batch returns `Ok`). |
| `load_identities_batch` | SignalStore | default | The default answers `None`, and the identity cache then warms nothing ahead: each identity is read on its own when first used, as before. A batch read only saves round trips. |
| `delete_identities_batch` | SignalStore | override | One transaction per batch (#104): one connection and one commit instead of one per row, and all-or-nothing, which the flush already assumes (it clears `dirty` only after the whole batch returns `Ok`). |
| `put_sessions_batch` | SignalStore | override | One transaction per batch (#104): one connection and one commit instead of one per row, and all-or-nothing, which the flush already assumes (it clears `dirty` only after the whole batch returns `Ok`). |
| `get_sessions_batch` | SignalStore | override | Fixed-size `IN` list of 100 values per query, the last chunk padded with a repeat (#104): one statement text, no round trip per item. |
| `delete_sessions_batch` | SignalStore | override | One transaction per batch (#104): one connection and one commit instead of one per row, and all-or-nothing, which the flush already assumes (it clears `dirty` only after the whole batch returns `Ok`). |
| `has_session` | SignalStore | default | `get_session(..).is_some()` is the exact answer; a dedicated `EXISTS` only saves reading the record. |
| `has_signal_state_for_user` | SignalStore | default | The default answers `true`, the conservative value: the caller then runs its full per-device PN to LID migration scan instead of skipping it. Slower, never wrong. |
| `get_signal_addresses_for_user` | SignalStore | override | The default fails, and the library calls it with `?` when a known contact's verified identity changes: the contact's device-list resolution then fails, in a group refresh too, and the identity-change event never reaches the edge. One shared statement over sessions, identities and sender-key devices, matched by exact prefix (not `LIKE`, not a collation-dependent range). |
| `initialize_mobile_device` | DeviceStore | default | Atomic setup of a store for a mobile primary registration. wamux pairs companions only, so the library never calls it; the default refuses, which is the honest answer. |
| `store_prekeys_batch` | SignalStore | override | One transaction per batch (#104): one connection and one commit instead of one per row, and all-or-nothing, which the flush already assumes (it clears `dirty` only after the whole batch returns `Ok`). |
| `store_packed_prekeys` | SignalStore | default | The default writes the generated batch through `store_prekeys_batch`, which the families override with one transaction (#104). Keeping prekeys packed is an in-memory layout the SQL rows do not have. |
| `load_prekeys_batch` | SignalStore | override | Fixed-size `IN` list of 100 values per query, the last chunk padded with a repeat (#104): one statement text, no round trip per item. |
| `remove_prekeys_batch` | SignalStore | override | One transaction per batch (#104): one connection and one commit instead of one per row, and all-or-nothing, which the flush already assumes (it clears `dirty` only after the whole batch returns `Ok`). |
| `put_sender_keys_batch` | SignalStore | override | One transaction per batch (#104): one connection and one commit instead of one per row, and all-or-nothing, which the flush already assumes (it clears `dirty` only after the whole batch returns `Ok`). |
| `delete_sender_keys_batch` | SignalStore | override | One transaction per batch (#104): one connection and one commit instead of one per row, and all-or-nothing, which the flush already assumes (it clears `dirty` only after the whole batch returns `Ok`). |
| `get_mutation_macs` | AppSyncStore | override | Fixed-size `IN` list of 100 values per query, the last chunk padded with a repeat (#104): one statement text, no round trip per item. |
| `commit_patch_with_labels` | AppSyncStore | default | Delegates to `commit_patch`, which both engines override with one transaction, and drops the label commit: a materialized label projection would be business state in a relay (#303). |
| `set_version_with_labels` | AppSyncStore | default | Delegates to `set_version` and drops the label commit, for the same reason as `commit_patch_with_labels`. |
| `read_chat_labels` | AppSyncStore | default | Answers `Uninitialized`, which is true: wamux stores no label projection. The library withholds a conflict baseline for labels only on `Partial`, so no sync is blocked (#303). |
| `read_all_chat_labels` | AppSyncStore | default | Like `read_chat_labels`: answers `Uninitialized`, because wamux stores no label projection (#303). |
| `put_lid_mappings` | ProtocolStore | override | One transaction per batch (#104): one connection and one commit instead of one per row, and all-or-nothing, which the flush already assumes (it clears `dirty` only after the whole batch returns `Ok`). |
| `delete_expired_base_keys` | ProtocolStore | override | The default is `Ok(0)`, and the keepalive sweep calls it every cycle with a one-hour cutoff: `base_keys` was never pruned. |
| `update_device_lists` | ProtocolStore | override | One transaction per batch (#104): one connection and one commit instead of one per row, and all-or-nothing, which the flush already assumes (it clears `dirty` only after the whole batch returns `Ok`). |
| `get_devices_batch` | ProtocolStore | override | Fixed-size `IN` list of 100 values per query, the last chunk padded with a repeat (#104): one statement text, no round trip per item. |
| `get_group_metadata` | ProtocolStore | default | Opt-in persisted cache for the participant-phash re-query skip. The in-memory L1 covers a live session; without persistence a group is queried in full once after a restart. Persisting it needs a new table for a cache. |
| `put_group_metadata` | ProtocolStore | default | Same opt-in cache as `get_group_metadata`: the no-op keeps it off. |
| `delete_group_metadata` | ProtocolStore | default | Same opt-in cache as `get_group_metadata`: nothing is persisted, so there is nothing to delete. |
| `get_tc_tokens` | ProtocolStore | override | Fixed-size `IN` list of 100 values per query, the last chunk padded with a repeat (#104): one statement text, no round trip per item. Answers in the order asked, `None` where no row. |
| `get_sent_message` | ProtocolStore | override | The default errors with `Unsupported`, so a group repair or resend that missed the in-memory recent-message cache found no payload. |
| `store_pending_inbound` | ProtocolStore | default | The pending inbound buffer backs `InboundDurabilityHook` only (`ClientBuilder::with_inbound_durability_hook`). wamux registers no hook, so the library never calls it; the default fails closed, which is the right answer if one ever did. |
| `get_pending_inbound` | ProtocolStore | default | Hook-only, like `store_pending_inbound`: fails closed. |
| `delete_pending_inbound` | ProtocolStore | default | Hook-only, like `store_pending_inbound`: fails closed. |
| `delete_expired_pending_inbound` | ProtocolStore | default | The keepalive sweep calls it for every backend; with no buffer there is nothing to expire, and the default `Ok(0)` says so. |
| `store_pending_inbound_batch` | ProtocolStore | default | Hook-only: loops over `store_pending_inbound`, which fails closed. |
| `delete_pending_inbound_batch` | ProtocolStore | default | Hook-only: loops over `delete_pending_inbound`, which fails closed. |
| `read_pending_inbound_bounded` | ProtocolStore | default | Hook-only: the bounded read is called with the lease of a registered durability hook, and the core registers none (`ClientBuilder::with_inbound_durability_hook`). The default fails closed. |
| `read_pending_inbound_group_bounded` | ProtocolStore | default | Hook-only, like `read_pending_inbound_bounded`: fails closed. |
| `replace_pending_inbound_if` | ProtocolStore | default | Hook-only, like `read_pending_inbound_bounded`: fails closed. |
| `delete_pending_inbound_if` | ProtocolStore | default | Hook-only, like `read_pending_inbound_bounded`: fails closed. |
| `insert_pending_batch_if_missing` | ProtocolStore | default | Hook-only, and the library calls it only when `supports_pending_insert_batch()` is true, which it is not on the default: never reached. If it were, the default fails closed. |
| `delete_pending_inbound_batch_if` | ProtocolStore | default | Hook-only, like `read_pending_inbound_bounded`. The default answers `None` ("no batch form"), and the caller then cleans the rows one by one. |
| `store_scheduled_sent_message` | ProtocolStore | default | Reached only when the daemon sends a scheduled message, which it does not expose. The default reads through `get_sent_message` and stores through `store_sent_message`, both implemented, with the usual retry expiry. |
| `snapshot_db` | DeviceStore | default | A debugging snapshot of the database to a file, on library request. The relay writes no files of its own; the operator backs the store up. |
| `resource_report` | DeviceStore | default | "Not reported" is accurate: the engines do not introspect their memory. |
| `maintenance` | DeviceStore | override | SQLite: `PRAGMA analysis_limit = 400`, `PRAGMA optimize` and `PRAGMA wal_checkpoint(TRUNCATE)`, a busy checkpoint skipped, not failed (#104). Postgres: nothing, autovacuum does the upkeep. |
| `put_msg_secret` | MsgSecretStore | default | A wrapper over `put_msg_secrets` with no expiry, which both engines implement; nothing to add. |
| `get_msg_secret` | MsgSecretStore | override | The default goes through `get_stored_msg_secret` and validates the stored secret's length; both engines read and decrypt the stored column directly and hand it back as stored. |
| `apply_wasa_root_update` | MsgSecretStore | default | Muse AI root secrets: reached only when a host stores WASA roots to message Muse bots, which the daemon does not expose. The default refuses, which is the honest answer. |
| `get_wasa_active_root_with_secret` | MsgSecretStore | default | Same as `apply_wasa_root_update`: only a Muse sender reads it, and the daemon is not one. The default refuses. |
| `put_group_retirement_intent` | ProtocolStore | default | The library treats the default's `Unsupported` as "no durable record" (`intent_unsupported`) and still retires the sender key in memory. What is lost is the obligation across a crash between a participant removal and the rotation. Kept on the default for the v0.9.0 bump; persisting it is a follow-up (#318). |
| `group_retirement_intent` | ProtocolStore | default | Reads `Unsupported`, which the library takes as "not pending" (see `put_group_retirement_intent`). |
| `clear_group_retirement_intent` | ProtocolStore | default | Refuses with `Unsupported`; the library only calls it with a token it just recorded, and `put_group_retirement_intent` records none here. |
| `get_device_account_type` | ProtocolStore | default | Answers unknown. Every library path that reads it first asks `supports_device_account_types()`, which is `false` on the default, so the account type is never consulted and never mistaken for observed E2EE. |
| `get_device_account_types` | ProtocolStore | default | Loops over the single read, so unknown, for the reason in `get_device_account_type`. |
| `update_device_list_with_account_type` | ProtocolStore | default | Forwards to `update_device_list` and drops the account type, the legacy behaviour the library keeps for backends that report no support. |
| `update_device_lists_with_account_types` | ProtocolStore | default | Forwards the batch to the plain device list update, like the single form. |
| `read_business_directory` | AppSyncStore | default | Answers `None`: business agent and chat assignments stay in memory for the client's lifetime. They are business state, which a relay does not materialize (same reason as the labels, #303). |
| `replace_business_directory_if_match` | AppSyncStore | default | Answers `Ok(false)` because no directory is stored (see `read_business_directory`). |
| `commit_app_state_with_directory` | AppSyncStore | default | Delegates to the existing `commit_*_with_labels` methods and drops the directory, so the cursor commit stays as atomic as before. |
| `commit_app_state_with_directory_and_lease` | AppSyncStore | default | Same as `commit_app_state_with_directory`, with the completion lease released by the delegate. |
| `store_kyber_prekeys` | SignalStore | default | Post-quantum Signal sessions (PQXDH) are off: the library only uses Kyber prekeys under a PQ policy the daemon never sets (`PqSignalPolicy` defaults to classic), and `supports_kyber_prekeys()` stays `false` on the default. Turn this into an override before the daemon enables PQ. |
| `load_kyber_prekey` | SignalStore | default | Post-quantum Signal sessions (PQXDH) are off: the library only uses Kyber prekeys under a PQ policy the daemon never sets (`PqSignalPolicy` defaults to classic), and `supports_kyber_prekeys()` stays `false` on the default. Turn this into an override before the daemon enables PQ. |
| `mark_kyber_prekeys_uploaded` | SignalStore | default | Post-quantum Signal sessions (PQXDH) are off: the library only uses Kyber prekeys under a PQ policy the daemon never sets (`PqSignalPolicy` defaults to classic), and `supports_kyber_prekeys()` stays `false` on the default. Turn this into an override before the daemon enables PQ. |
| `remove_kyber_prekeys` | SignalStore | default | Post-quantum Signal sessions (PQXDH) are off: the library only uses Kyber prekeys under a PQ policy the daemon never sets (`PqSignalPolicy` defaults to classic), and `supports_kyber_prekeys()` stays `false` on the default. Turn this into an override before the daemon enables PQ. |
| `reserve_kyber_prekey_ids` | SignalStore | default | Post-quantum Signal sessions (PQXDH) are off: the library only uses Kyber prekeys under a PQ policy the daemon never sets (`PqSignalPolicy` defaults to classic), and `supports_kyber_prekeys()` stays `false` on the default. Turn this into an override before the daemon enables PQ. |
| `load_kyber_set_plan` | SignalStore | default | Post-quantum Signal sessions (PQXDH) are off: the library only uses Kyber prekeys under a PQ policy the daemon never sets (`PqSignalPolicy` defaults to classic), and `supports_kyber_prekeys()` stays `false` on the default. Turn this into an override before the daemon enables PQ. |
| `set_kyber_set_plan` | SignalStore | default | Post-quantum Signal sessions (PQXDH) are off: the library only uses Kyber prekeys under a PQ policy the daemon never sets (`PqSignalPolicy` defaults to classic), and `supports_kyber_prekeys()` stays `false` on the default. Turn this into an override before the daemon enables PQ. |
| `load_latest_kyber_last_resort` | SignalStore | default | Post-quantum Signal sessions (PQXDH) are off: the library only uses Kyber prekeys under a PQ policy the daemon never sets (`PqSignalPolicy` defaults to classic), and `supports_kyber_prekeys()` stays `false` on the default. Turn this into an override before the daemon enables PQ. |
| `load_pq_migrated` | SignalStore | default | Post-quantum Signal sessions (PQXDH) are off: the library only uses Kyber prekeys under a PQ policy the daemon never sets (`PqSignalPolicy` defaults to classic), and `supports_kyber_prekeys()` stays `false` on the default. Turn this into an override before the daemon enables PQ. |
| `set_pq_migrated` | SignalStore | default | Post-quantum Signal sessions (PQXDH) are off: the library only uses Kyber prekeys under a PQ policy the daemon never sets (`PqSignalPolicy` defaults to classic), and `supports_kyber_prekeys()` stays `false` on the default. Turn this into an override before the daemon enables PQ. |
| `put_sessions_and_retire_kyber_prekeys` | SignalStore | default | Post-quantum Signal sessions (PQXDH) are off: the library only uses Kyber prekeys under a PQ policy the daemon never sets (`PqSignalPolicy` defaults to classic), and `supports_kyber_prekeys()` stays `false` on the default. Turn this into an override before the daemon enables PQ. |
