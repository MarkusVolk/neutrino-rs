//! When the guide scan may run, and which channels it takes.

use super::tests::state;
use super::*;

const NOW: Moment = Moment { now: 1_798_836_450, right: true };

#[test]
fn it_runs_while_nobody_needs_the_tuner() {
    let Some(mut s) = state("guide-scan") else { return };
    // the clock is not right yet
    s.start();
    assert!(!s.may_scan_guide(2));
    s.tick(NOW);
    assert!(s.may_scan_guide(2));
    // the only tuner belongs to live TV
    assert!(!s.may_scan_guide(1));
    s.settings.set(table::EPG_SCAN_MODE, 2);
    assert!(!s.may_scan_guide(2));
    s.go_to_standby(false);
    assert!(s.may_scan_guide(1));
    s.settings.set(table::EPG_SCAN_MODE, 1);
    assert!(!s.may_scan_guide(1));
    s.settings.set(table::EPG_SCAN_MODE, 0);
    s.wake(false);
    assert!(!s.may_scan_guide(2));
}

#[test]
fn the_channels_follow_the_setting() {
    let Some(mut s) = state("guide-scan-channels") else { return };
    s.start();
    s.tick(NOW);
    s.settings.set(table::EPG_SCAN, 3);
    assert!(s.scanned_channels().is_empty());
    let lists = Arc::get_mut(&mut s.lists).unwrap();
    lists.tv[0].scanned = true;
    let marked = lists.tv[0].channels.clone();
    assert_eq!(s.scanned_channels(), marked);
    s.settings.set(table::EPG_SCAN, 1);
    assert!(!s.scanned_channels().is_empty());
}
