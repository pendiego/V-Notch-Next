#![cfg(windows)]

use vnotch_rust::sys::m05::{AiUsageMonitorHost, AiUsageMonitorSettings};

#[test]
#[ignore = "needs the live OpenCode Go account or network"]
#[allow(
    clippy::print_stdout,
    reason = "prints the OpenCode Go state and windows for a manual check"
)]
fn live_opencode_go_refresh() {
    let host = AiUsageMonitorHost::default();
    host.apply_settings(AiUsageMonitorSettings {
        enable_codex: false,
        enable_claude: false,
        enable_opencode_go: true,
        codex_exe_override: None,
        allow_omp: true,
    });
    let snapshot = host.refresh(true).expect("refresh");
    let usage = snapshot.opencode_go.expect("opencode go snapshot");
    println!(
        "OPENCODE_GO state={:?} provider={} plan={:?} windows={}",
        usage.state,
        usage.provider,
        usage.plan,
        usage.windows.len()
    );
    for window in &usage.windows {
        println!(
            "WINDOW {} used={} resets={:?}",
            window.label_key, window.used_percent, window.resets_at_unix_sec
        );
    }
    assert_eq!(usage.provider, "OpenCode Go");
}
