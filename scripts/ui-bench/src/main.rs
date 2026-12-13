use tauri::Manager;
#[tauri::command]
fn report(app: tauri::AppHandle, data: serde_json::Value) {
    println!("RESULT {}", data);
    if data.get("end").is_some() {
        app.exit(0);
    }
}
#[tauri::command]
fn sample() -> serde_json::Value {
    let pid = PID.load(std::sync::atomic::Ordering::Relaxed);
    unsafe {
        let mut t: libc::proc_taskinfo = std::mem::zeroed();
        let bytes = libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTASKINFO,
            0,
            (&mut t as *mut libc::proc_taskinfo).cast(),
            std::mem::size_of_val(&t) as i32,
        );
        let mut scale = libc::mach_timebase_info_data_t { numer: 0, denom: 0 };
        libc::mach_timebase_info(&mut scale);
        let ticks = t.pti_total_user + t.pti_total_system;
        let cpu_ms = ticks as f64 * scale.numer as f64 / scale.denom as f64 / 1e6;
        assert_eq!(bytes as usize, std::mem::size_of_val(&t));
        serde_json::json!({"pid":pid,"bytes":bytes,"cpu_ms":cpu_ms,"rss":t.pti_resident_size})
    }
}
static PID: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);
#[tauri::command]
fn config() -> Vec<String> {
    std::env::args().skip(1).collect()
}
fn main() {
    tauri::Builder::default()
        .on_page_load(|w, _| {
            w.with_webview(|wv| unsafe {
                let obj = &*(wv.inner() as *const objc2::runtime::AnyObject);
                let pid: i32 = objc2::msg_send![obj, _webProcessIdentifier];
                PID.store(pid, std::sync::atomic::Ordering::Relaxed);
            })
            .unwrap();
        })
        .setup(|app| {
            app.get_webview_window("main").unwrap().with_webview(|wv| unsafe {
                let obj = &*(wv.inner() as *const objc2::runtime::AnyObject);
                let pid: i32 = objc2::msg_send![obj, _webProcessIdentifier];
                PID.store(pid, std::sync::atomic::Ordering::Relaxed);
            })?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![report, sample, config])
        .run(tauri::generate_context!())
        .unwrap();
}
