//! Offline-first batched op-log sync protocol types and LocalStore driver
//! matching Anyset's Cloudflare Worker / `UserLiftingDO` `/sync` contract.

use anyset_domain::SyncOp;
use anyset_storage::{ApplyRemoteResult, LocalStore, StorageError};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncRequest {
    pub client_id: String,
    pub last_seq: i64,
    pub ops: Vec<SyncOp>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncResponse {
    pub accepted_count: usize,
    pub deduped_count: usize,
    pub latest_seq: i64,
    pub new_ops: Vec<SyncOp>,
}

/// Builds the next outbound `/sync` batch from the local SQLite outbox.
pub fn build_sync_request(store: &LocalStore, batch_limit: usize) -> Result<SyncRequest, StorageError> {
    Ok(SyncRequest {
        client_id: store.client_id().to_string(),
        last_seq: store.last_synced_seq()?,
        ops: store.pending_outbox(batch_limit)?,
    })
}

/// Commits a server `/sync` response atomically into `LocalStore`:
/// marks sent outbox ops as synced and projects all remote `new_ops` idempotently.
pub fn commit_sync_response(
    store: &mut LocalStore,
    sent_op_ids: &[String],
    resp: &SyncResponse,
) -> Result<ApplyRemoteResult, StorageError> {
    store.mark_outbox_synced(sent_op_ids, resp.latest_seq)?;
    store.apply_remote_ops(&resp.new_ops, resp.latest_seq)
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyset_domain::Location;

    #[test]
    fn builds_and_commits_sync_batch_against_local_store() {
        let mut phone = LocalStore::open_in_memory("pixel-9").unwrap();
        let mut tablet = LocalStore::open_in_memory("tablet-1").unwrap();

        phone
            .upsert_location(&Location {
                id: "loc-gym".into(),
                name: "Commercial Gym".into(),
                kind: "commercial".into(),
                is_default: false,
                updated_at: 3000,
            })
            .unwrap();

        let req = build_sync_request(&phone, 50).unwrap();
        assert_eq!(req.ops.len(), 1);
        assert_eq!(req.last_seq, 0);

        let sent_ids: Vec<String> = req.ops.iter().map(|o| o.op_id.clone()).collect();
        let server_resp = SyncResponse {
            accepted_count: 1,
            deduped_count: 0,
            latest_seq: 1,
            new_ops: req.ops.clone(),
        };

        commit_sync_response(&mut phone, &sent_ids, &server_resp).unwrap();
        assert_eq!(phone.pending_outbox(50).unwrap().len(), 0);
        assert_eq!(phone.last_synced_seq().unwrap(), 1);

        let tablet_res = commit_sync_response(&mut tablet, &[], &server_resp).unwrap();
        assert_eq!(tablet_res.applied_count, 1);
        assert_eq!(tablet.list_locations().unwrap()[0].name, "Commercial Gym");
    }
}
