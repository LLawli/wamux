//! Answered calls through the socket (#304): `AcceptCall`, `CallMedia` and
//! `EndCall` over a real Unix socket and tonic client, with the account logged
//! in against `MockWaServer`. The offers are published on the account's own
//! event path, and the media stack is `fake::FakeEngine`.

mod accept;
mod fake;
mod group;
mod harness;
mod lifecycle;
mod media;
