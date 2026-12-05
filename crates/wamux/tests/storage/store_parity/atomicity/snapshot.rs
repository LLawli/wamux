//! `commit_snapshot_with_labels` is one transaction (#303): the MAC clear, the
//! MAC insert and the version become visible together, or the next patch's
//! ltHash is computed from a set no server ever had.

use wacore::appstate::hash::HashState;
use wacore::store::traits::Backend;

use super::{LOW, MAC_IN, Rigged, mac, rejected, rigged_postgres, rigged_sqlite, unrig};
use crate::store_parity::harness::{self, Harness};

const OTHER: &str = "critical_block";
const OLD_A: [u8; 32] = [0xA1; 32];
const OLD_B: [u8; 32] = [0xB2; 32];
const NEW_C: [u8; 32] = [0xC3; 32];

fn state(version: u64) -> HashState {
    HashState {
        version,
        ..HashState::default()
    }
}

async fn version_of(b: &dyn Backend, name: &str) -> Option<u64> {
    b.get_version(name).await.unwrap().map(|s| s.version)
}

async fn mac_of(b: &dyn Backend, name: &str, index: [u8; 32]) -> Option<Vec<u8>> {
    b.get_mutation_mac(name, &index).await.unwrap()
}

/// The snapshot would drop A and add C plus the rejected one. Nothing of it may
/// land: the version stays 1, A stays and C is absent.
async fn commit_snapshot_is_atomic(rigged: Rigged) {
    let b = &*rigged.backend;
    b.commit_patch(LOW, state(1), &[], &[mac(OLD_A, 1)])
        .await
        .unwrap();
    let result = b
        .commit_snapshot_with_labels(LOW, state(5), &[mac(NEW_C, 3), mac(MAC_IN, 4)], None)
        .await;
    rejected(result, "commit_snapshot_with_labels");
    assert_eq!(version_of(b, LOW).await, Some(1), "version moved");
    assert_eq!(
        mac_of(b, LOW, OLD_A).await,
        Some(vec![1; 32]),
        "MACs cleared"
    );
    assert_eq!(mac_of(b, LOW, NEW_C).await, None, "new MAC landed");
    unrig(rigged).await;
}

/// A snapshot is a new baseline for ONE collection of ONE account: its old MACs
/// go, the new ones and the version land, and nothing else moves.
async fn commit_snapshot_replaces_macs(h: Harness) {
    let t = h.two_accounts("snapshot-commit").await;
    let both = [mac(OLD_A, 1), mac(OLD_B, 2)];
    t.ba.commit_patch(LOW, state(1), &[], &both).await.unwrap();
    t.ba.commit_patch(OTHER, state(2), &[], &both)
        .await
        .unwrap();
    t.bb.commit_patch(LOW, state(3), &[], &both).await.unwrap();

    t.ba.commit_snapshot_with_labels(LOW, state(7), &[mac(NEW_C, 9)], None)
        .await
        .unwrap();

    assert_eq!(version_of(&*t.ba, LOW).await, Some(7));
    assert_eq!(mac_of(&*t.ba, LOW, OLD_A).await, None, "old MAC survived");
    assert_eq!(mac_of(&*t.ba, LOW, OLD_B).await, None, "old MAC survived");
    assert_eq!(mac_of(&*t.ba, LOW, NEW_C).await, Some(vec![9; 32]));
    assert_eq!(version_of(&*t.ba, OTHER).await, Some(2));
    assert_eq!(mac_of(&*t.ba, OTHER, OLD_A).await, Some(vec![1; 32]));
    assert_eq!(version_of(&*t.bb, LOW).await, Some(3));
    assert_eq!(mac_of(&*t.bb, LOW, OLD_A).await, Some(vec![1; 32]));
    h.drop_accounts(t).await;
}

#[tokio::test]
async fn postgres_commit_snapshot_is_atomic() {
    commit_snapshot_is_atomic(rigged_postgres().await).await;
}

#[tokio::test]
async fn sqlite_commit_snapshot_is_atomic() {
    commit_snapshot_is_atomic(rigged_sqlite().await).await;
}

#[cfg(feature = "turso")]
#[tokio::test]
async fn turso_commit_snapshot_is_atomic() {
    commit_snapshot_is_atomic(super::rigged_turso().await).await;
}

#[tokio::test]
async fn postgres_commit_snapshot_replaces_macs() {
    commit_snapshot_replaces_macs(harness::postgres().await).await;
}

#[tokio::test]
async fn sqlite_commit_snapshot_replaces_macs() {
    commit_snapshot_replaces_macs(harness::sqlite().await).await;
}

#[cfg(feature = "turso")]
#[tokio::test]
async fn turso_commit_snapshot_replaces_macs() {
    commit_snapshot_replaces_macs(harness::turso().await).await;
}
