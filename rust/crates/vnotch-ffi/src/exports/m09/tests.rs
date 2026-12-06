//! Unit, Miri pointer-safety, and OS integration tests for M09 Spotlight FFI exports.

use std::ptr::{null, null_mut};

use crate::abi::{VnOwnedBytes, VnStatus, vn_free_bytes};

use super::*;

fn u32_len(len: usize) -> u32 {
    u32::try_from(len).unwrap()
}

fn take_owned_string(bytes: VnOwnedBytes) -> String {
    if bytes.ptr.is_null() || bytes.len == 0 {
        return String::new();
    }
    // SAFETY: `bytes` came from `VnOwnedBytes` returned by our FFI export.
    let s = unsafe { std::slice::from_raw_parts(bytes.ptr, bytes.len as usize) }.to_vec();
    assert_eq!(vn_free_bytes(bytes.ptr, bytes.len), VnStatus::Ok as i32);
    String::from_utf8(s).unwrap()
}

#[test]
fn miri_safe_abi_null_and_misaligned_rejections() {
    let inv = VnStatus::InvalidArg as i32;
    assert_eq!(vn_spotlight_event_session_create(0, null_mut()), inv);
    assert_eq!(vn_spotlight_engine_create(0, null(), 0, null_mut()), inv);
}

#[cfg_attr(miri, ignore)]
#[test]
fn engine_latest_query_single_flight_and_prefs_commands() {
    let (mut session, mut engine, mut last_gen) = (0i64, 0i64, 0u64);
    assert_eq!(vn_spotlight_event_session_create(0, &raw mut session), 0);
    let cfg = r#"{"decimalSeparator":",","negativeSign":"-"}"#;
    assert_eq!(
        vn_spotlight_engine_create(session, cfg.as_ptr(), u32_len(cfg.len()), &raw mut engine),
        0
    );
    for i in 1..=100u64 {
        let q = format!("{i} + 1,5");
        let req = VnSpotlightQueryReq {
            query_utf8: q.as_ptr(),
            query_len: u32_len(q.len()),
            limit: 10,
        };
        assert_eq!(
            vn_spotlight_engine_submit_query(engine, &raw const req, &raw mut last_gen),
            0
        );
        assert_eq!(last_gen, i);
    }
    verify_engine_prefs_and_events(session, engine);
    assert_eq!(vn_spotlight_engine_destroy(engine), 0);
    assert_eq!(vn_spotlight_event_session_destroy(session), 0);
}

fn verify_engine_prefs_and_events(session: i64, engine: i64) {
    let prefs_req = VnSpotlightPrefsCmdReq {
        op: 0,
        payload_len: 0,
        payload_json_utf8: null(),
    };
    let (mut prefs_out, mut events_out) = (VnOwnedBytes::empty(), VnOwnedBytes::empty());
    assert_eq!(
        vn_spotlight_engine_prefs_command(engine, &raw const prefs_req, &raw mut prefs_out),
        0
    );
    assert!(take_owned_string(prefs_out).contains("ExcludedFolders"));
    assert_eq!(
        vn_spotlight_event_session_poll(session, 256, &raw mut events_out),
        0
    );
    let polled = take_owned_string(events_out);
    assert!(polled.contains("101,5"), "events: {polled}");
    assert!(polled.contains("100 + 1,5 ="), "calc subtitle: {polled}");
    assert!(polled.contains("1100.0"), "calc score: {polled}");

    let clear_cfg = r#"{"preferences":{"apps":[],"excludedFolders":[]}}"#;
    assert_eq!(
        vn_spotlight_engine_update_prefs(engine, clear_cfg.as_ptr(), u32_len(clear_cfg.len())),
        0
    );
    assert_eq!(
        vn_spotlight_engine_prefs_command(engine, &raw const prefs_req, &raw mut prefs_out),
        0
    );
    let cleared = take_owned_string(prefs_out);
    assert!(cleared.contains("\"Apps\":[]"), "cleared: {cleared}");
}

#[cfg(not(miri))]
mod os_mock_helpers {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::sync::{Arc, mpsc};

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CREATESTRUCTW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
        GWLP_USERDATA, GetMessageW, GetWindowLongPtrW, HWND_MESSAGE, MSG, PostMessageW,
        PostQuitMessage, RegisterClassExW, SendMessageW, SetWindowLongPtrW, TranslateMessage,
        UnregisterClassW, WM_APP, WM_COPYDATA, WM_DESTROY, WM_NCCREATE, WNDCLASSEXW,
    };

    use crate::sys::m03::to_wide_null;

    use super::u32_len;

    pub struct MockCfg {
        pub reply_bad_nonce: bool,
    }

    pub struct MockWindow {
        hwnd: isize,
        class_w: Vec<u16>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl Drop for MockWindow {
        fn drop(&mut self) {
            // SAFETY: Posts `WM_APP` stop message to our active mock `HWND_MESSAGE` window.
            unsafe {
                let _ = PostMessageW(self.hwnd as HWND, WM_APP, 0, 0);
            }
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
            // SAFETY: Thread exited and destroyed its window; unregister test window class.
            unsafe {
                let _ = UnregisterClassW(self.class_w.as_ptr(), GetModuleHandleW(null()));
            }
        }
    }

    pub fn spawn_mock_window(class: &str, reply_bad_nonce: bool) -> MockWindow {
        let wide = to_wide_null(class).unwrap();
        let w2 = wide.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        let jh = std::thread::spawn(move || mock_thread_main(&w2, reply_bad_nonce, &tx));
        MockWindow {
            hwnd: rx.recv().unwrap(),
            class_w: wide,
            thread: Some(jh),
        }
    }

    fn create_mock_hwnd(w2: &[u16], ptr: *mut c_void) -> isize {
        // SAFETY: Current module HINSTANCE for test `HWND_MESSAGE` registration.
        let hinst = unsafe { GetModuleHandleW(null()) };
        let wc = WNDCLASSEXW {
            cbSize: u32_len(size_of::<WNDCLASSEXW>()),
            style: 0,
            lpfnWndProc: Some(mock_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: w2.as_ptr(),
            hIconSm: null_mut(),
        };
        // SAFETY: Valid `WNDCLASSEXW` descriptor and NUL-terminated class name.
        unsafe {
            RegisterClassExW(&raw const wc);
            CreateWindowExW(
                0,
                w2.as_ptr(),
                w2.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                null_mut(),
                hinst,
                ptr,
            ) as isize
        }
    }

    fn mock_thread_main(w2: &[u16], reply_bad_nonce: bool, tx: &mpsc::SyncSender<isize>) {
        let cfg_arc = Arc::new(MockCfg { reply_bad_nonce });
        let hwnd = create_mock_hwnd(w2, Arc::as_ptr(&cfg_arc).cast_mut().cast::<c_void>());
        let _ = tx.send(hwnd);
        let mut msg = MSG::default();
        // SAFETY: Standard Win32 message pump.
        while unsafe { GetMessageW(&raw mut msg, null_mut(), 0, 0) } > 0 {
            // SAFETY: `msg` populated by `GetMessageW`.
            unsafe {
                let _ = TranslateMessage(&raw const msg);
                DispatchMessageW(&raw const msg);
            }
        }
        drop(cfg_arc);
    }

    unsafe extern "system" fn mock_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        match m {
            WM_NCCREATE => {
                // SAFETY: `l` is `CREATESTRUCTW*` during `WM_NCCREATE`.
                let cs = unsafe { &*(l as *const CREATESTRUCTW) };
                // SAFETY: Stores `MockCfg` raw pointer in `GWLP_USERDATA`.
                unsafe { SetWindowLongPtrW(h, GWLP_USERDATA, cs.lpCreateParams as isize) };
                1
            }
            WM_COPYDATA => {
                handle_mock_copydata(h, w, l);
                1
            }
            WM_APP => {
                // SAFETY: Destroys mock window on its owning thread.
                unsafe {
                    let _ = DestroyWindow(h);
                }
                0
            }
            WM_DESTROY => {
                // SAFETY: Terminates mock message loop.
                unsafe { PostQuitMessage(0) };
                0
            }
            // SAFETY: Default window procedure fallback.
            _ => unsafe { DefWindowProcW(h, m, w, l) },
        }
    }

    fn handle_mock_copydata(h: HWND, w: WPARAM, l: LPARAM) {
        // SAFETY: Reads pointer stored in `GWLP_USERDATA`.
        let cfg_ptr = unsafe { GetWindowLongPtrW(h, GWLP_USERDATA) } as *const MockCfg;
        // SAFETY: `l` points to valid `COPYDATASTRUCT`.
        let cds = unsafe { &*(l as *const COPYDATASTRUCT) };
        // SAFETY: `cfg_ptr` is valid until `WM_DESTROY`; `cds.lpData` holds query header.
        let (cfg, pkt) = unsafe {
            (
                &*cfg_ptr,
                std::slice::from_raw_parts(cds.lpData.cast::<u8>(), cds.cbData as usize),
            )
        };
        let qid = u32::from_le_bytes([pkt[4], pkt[5], pkt[6], pkt[7]]);
        let reply_qid = if cfg.reply_bad_nonce {
            qid ^ 0xDEAD
        } else {
            qid
        };
        let mut reply = build_mock_reply_bytes("notes.txt", "C:\\Work");
        let mut r_cds = COPYDATASTRUCT {
            dwData: reply_qid as usize,
            cbData: u32_len(reply.len()),
            lpData: reply.as_mut_ptr().cast::<c_void>(),
        };
        // SAFETY: Synchronous reply back to `w as HWND`.
        unsafe {
            SendMessageW(
                w as HWND,
                WM_COPYDATA,
                h as WPARAM,
                (&raw mut r_cds) as LPARAM,
            )
        };
    }

    fn build_mock_reply_bytes(name: &str, parent: &str) -> Vec<u8> {
        let mut out = vec![0u8; 40];
        out[20..24].copy_from_slice(&1u32.to_le_bytes());
        let name_off = u32_len(out.len());
        for u in name.encode_utf16().chain([0]) {
            out.extend_from_slice(&u.to_le_bytes());
        }
        let path_off = u32_len(out.len());
        for u in parent.encode_utf16().chain([0]) {
            out.extend_from_slice(&u.to_le_bytes());
        }
        out[28..32].copy_from_slice(&0i32.to_le_bytes());
        out[32..36].copy_from_slice(&name_off.to_le_bytes());
        out[36..40].copy_from_slice(&path_off.to_le_bytes());
        out
    }
}

#[cfg(not(miri))]
#[test]
fn everything_ipc_mock_hwnd_message_nonce_and_timeout() {
    use crate::sys::m09::everything_ipc::{EverythingIpcClient, EverythingQueryReq};
    use crate::sys::m09::shared_tokio_runtime;

    let rt = shared_tokio_runtime().unwrap();
    let cls_ok = format!("VNotchMockEvOk_{}", std::process::id());
    let _mock_ok = os_mock_helpers::spawn_mock_window(&cls_ok, false);
    let client_ok = EverythingIpcClient::with_timeout_ms(200).unwrap();
    let rows = rt
        .block_on(client_ok.query_window(EverythingQueryReq {
            window_class: &cls_ok,
            query: "notes",
            search_flags: 0,
            max_results: 10,
        }))
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "notes.txt");

    let cls_bad = format!("VNotchMockEvBad_{}", std::process::id());
    let _mock_bad = os_mock_helpers::spawn_mock_window(&cls_bad, true);
    let client_bad = EverythingIpcClient::with_timeout_ms(80).unwrap();
    assert!(
        rt.block_on(client_bad.query_window(EverythingQueryReq {
            window_class: &cls_bad,
            query: "notes",
            search_flags: 0,
            max_results: 10,
        }))
        .is_err()
    );
}

#[cfg_attr(miri, ignore)]
#[test]
fn round1_os_fixes_backup_launcher_and_start_menu() {
    use crate::sys::m03::Win32FileReplacer;
    use crate::sys::m09::shell_launcher::execute_target;
    use vnotch_core::seam::FileReplacer as _;

    let root = std::env::temp_dir().join(format!("vn_m09_r1_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();

    let (dst, bak, tmp) = (
        root.join("index.enc"),
        root.join("index.enc.bak"),
        root.join("index.enc.tmp"),
    );
    std::fs::write(&dst, b"old-manifest").unwrap();
    std::fs::write(&tmp, b"new-manifest").unwrap();
    Win32FileReplacer
        .replace_file_with_backup(
            &tmp.to_string_lossy(),
            &dst.to_string_lossy(),
            Some(&bak.to_string_lossy()),
        )
        .unwrap();
    assert_eq!(std::fs::read(&bak).unwrap(), b"old-manifest");

    assert!(execute_target(r"\\server\share\evil.exe", false).is_err());
    assert!(execute_target("https://example.com", false).is_err());
    assert!(execute_target("ms-msdt:/id", false).is_err());

    verify_start_menu_normalization_and_precancel(&root);
    let _ = std::fs::remove_dir_all(&root);
}

fn verify_start_menu_normalization_and_precancel(root: &std::path::Path) {
    use crate::sys::m09::{
        dir_walk::{LocalFileSearchSession, LocalWalkRequest},
        shell_launcher::scan_start_menu_u16_pairs,
    };

    let programs = root.join("StartMenu").join("Programs");
    std::fs::create_dir_all(&programs).unwrap();
    std::fs::write(programs.join("AlphaTool.lnk"), b"").unwrap();
    let padded = format!(
        "  {}/StartMenu/  ",
        root.to_string_lossy().replace('\\', "/")
    );
    let padded_u16: Vec<u16> = padded.encode_utf16().collect();
    let (needed, fit) = scan_start_menu_u16_pairs(&padded_u16, None).unwrap();
    assert!(!fit && needed > 0);
    let mut out = vec![0u16; needed];
    let (written, ok) = scan_start_menu_u16_pairs(&padded_u16, Some(&mut out)).unwrap();
    assert!(ok && written == needed);
    let text = String::from_utf16_lossy(&out);
    assert!(text.contains("AlphaTool"));

    let session = LocalFileSearchSession::new();
    session.cancel();
    let outcome = session.run(&LocalWalkRequest {
        query: "AlphaTool".to_owned(),
        roots: vec![root.to_string_lossy().into_owned()],
        hidden_roots: Vec::new(),
        limit: 10,
        budget_ms: 500,
    });
    assert!(outcome.items.is_empty() && !outcome.partial);
}

#[test]
fn miri_safe_m09_abi_v2_pods_layout_check() {
    assert_eq!(std::mem::size_of::<VnSpotlightEntranceSizeReq>(), 56);
    assert_eq!(std::mem::align_of::<VnSpotlightEntranceSizeReq>(), 8);
    assert_eq!(std::mem::size_of::<VnSpotlightEntranceSizeOut>(), 16);
    assert_eq!(std::mem::align_of::<VnSpotlightEntranceSizeOut>(), 8);
    assert_eq!(std::mem::size_of::<VnSpotlightFallbackReq>(), 32);
    assert_eq!(std::mem::align_of::<VnSpotlightFallbackReq>(), 8);
}

#[test]
fn miri_safe_m09_abi_v2_layout_helpers_roundtrip() {
    let inv = VnStatus::InvalidArg as i32;
    assert_eq!(
        vn_spotlight_layout_resolve_measure_width_v2(600.0, 0.0, null_mut()),
        inv
    );
    let mut width = 0.0f64;
    assert_eq!(
        vn_spotlight_layout_resolve_measure_width_v2(600.0, 720.0, &raw mut width),
        0
    );
    assert!((width - 600.0).abs() < 1e-9);
    assert_eq!(
        vn_spotlight_layout_resolve_measure_width_v2(0.0, 720.0, &raw mut width),
        0
    );
    assert!((width - 720.0).abs() < 1e-9);
    let size_req = VnSpotlightEntranceSizeReq {
        measure_width: 600.0,
        desired_height: 100.0,
        actual_height: 80.0,
        margin_left: 4.0,
        margin_top: 0.0,
        margin_right: 4.0,
        margin_bottom: 0.0,
    };
    let mut size_out = VnSpotlightEntranceSizeOut::default();
    assert_eq!(
        vn_spotlight_layout_calculate_entrance_size_v2(null(), &raw mut size_out),
        inv
    );
    assert_eq!(
        vn_spotlight_layout_calculate_entrance_size_v2(&raw const size_req, &raw mut size_out),
        0
    );
    assert!((size_out.width - 592.0).abs() < 1e-9 && (size_out.height - 100.0).abs() < 1e-9);
}

#[test]
fn miri_safe_m09_abi_v2_catalog_and_launcher_helpers() {
    let mut fb_len = 0u32;
    assert_eq!(
        vn_spotlight_system_catalog_extract_fallback_len_v2(null(), 2, &raw mut fb_len),
        VnStatus::InvalidArg as i32
    );
    let kw = "Settings;fallback";
    assert_eq!(
        vn_spotlight_system_catalog_extract_fallback_len_v2(
            kw.as_ptr(),
            u32_len(kw.len()),
            &raw mut fb_len
        ),
        0
    );
    assert_eq!(fb_len, 8);

    let (text, key) = ("spotlight.sys.lock", "spotlight.sys.lock");
    let fb_req = VnSpotlightFallbackReq {
        text_utf8: text.as_ptr(),
        text_len: u32_len(text.len()),
        _pad0: 0,
        key_utf8: key.as_ptr(),
        key_len: u32_len(key.len()),
        _pad1: 0,
    };
    let mut use_fb = 0u8;
    assert_eq!(
        vn_spotlight_system_catalog_should_use_fallback_v2(&raw const fb_req, &raw mut use_fb),
        0
    );
    assert_eq!(use_fb, 1);
}

#[test]
fn miri_safe_m09_abi_v2_launcher_safety_roundtrip() {
    let (safe_t, apps_t) = ("C:\\Windows\\notepad.exe", "shell:AppsFolder\\App!Id");
    let (mut is_safe, mut is_apps) = (0u8, 0u8);
    assert_eq!(
        vn_spotlight_launcher_is_target_string_safe_v2(
            safe_t.as_ptr(),
            u32_len(safe_t.len()),
            &raw mut is_safe
        ),
        0
    );
    assert_eq!(is_safe, 1);
    assert_eq!(
        vn_spotlight_launcher_is_apps_folder_target_v2(
            apps_t.as_ptr(),
            u32_len(apps_t.len()),
            &raw mut is_apps
        ),
        0
    );
    assert_eq!(is_apps, 1);
}
