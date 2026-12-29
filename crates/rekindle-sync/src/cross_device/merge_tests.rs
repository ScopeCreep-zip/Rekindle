use rekindle_types::hybrid_time::HybridTime;

use super::*;

fn theme(name: &str, wall_ms: u64, tick: u32) -> SyncPreferences {
    SyncPreferences {
        theme: Some(name.to_string()),
        changed_at: HybridTime { wall_ms, tick },
        ..Default::default()
    }
}

/// Also when the clock did not move between the two changes.
#[test]
fn the_later_preferences_win_whichever_side_they_are_on() {
    let (earlier, later) = (theme("light", 5, 0), theme("dark", 5, 1));
    for merged in [
        merge_preferences(earlier.clone(), later.clone()),
        merge_preferences(later, earlier),
    ] {
        assert_eq!(merged.theme.as_deref(), Some("dark"));
    }
}

#[test]
fn manifest_merge_unions_and_takes_latest_joined_at() {
    let local = SyncManifest {
        communities: vec![SyncCommunityRef {
            community_id: "c1".to_string(),
            joined_at: 100,
            display_name: "old".to_string(),
        }],
    };
    let remote = SyncManifest {
        communities: vec![
            SyncCommunityRef {
                community_id: "c1".to_string(),
                joined_at: 200, // newer
                display_name: "renamed".to_string(),
            },
            SyncCommunityRef {
                community_id: "c2".to_string(),
                joined_at: 50,
                display_name: "added".to_string(),
            },
        ],
    };
    let merged = merge_manifest(local, remote);
    assert_eq!(merged.communities.len(), 2);
    let c1 = &merged.communities[0];
    assert_eq!(c1.community_id, "c1");
    assert_eq!(c1.joined_at, 200, "later joined_at wins");
    assert_eq!(c1.display_name, "renamed");
}

fn laptop(display_name: &str, paired_at: u64, unpaired_at: Option<u64>) -> DeviceList {
    DeviceList {
        devices: vec![DeviceListEntry {
            device_id: "d1".to_string(),
            device_public_key: "pk1".to_string(),
            display_name: display_name.to_string(),
            paired_at,
            unpaired_at,
        }],
    }
}

#[test]
fn device_list_merge_propagates_unpair() {
    let merged = merge_device_list(
        laptop("Laptop", 100, None),
        laptop("Laptop", 100, Some(200)),
    );
    assert_eq!(merged.devices[0].unpaired_at, Some(200));
}

/// Remote (paired) doesn't overwrite local (unpaired). Once unpaired, the
/// device stays unpaired until re-paired.
#[test]
fn device_list_merge_cannot_un_unpair() {
    let merged = merge_device_list(
        laptop("Laptop", 100, Some(150)),
        laptop("Laptop renamed", 200, None),
    );
    assert_eq!(merged.devices[0].unpaired_at, Some(150), "unpair sticks");
}
