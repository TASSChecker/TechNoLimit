//! Фреймген: отдельный процесс (тот же exe с ключом --framegen), который запускается только
//! по кнопке в лаунчере. Захватывает окно игры, строит промежуточные кадры на GPU и показывает
//! их в прозрачном для мыши окне поверх игры. Выключается кнопкой в лаунчере или Ctrl+Alt+G.
mod capture;
mod gpu;

use crate::{settings, win};
use std::{
    sync::{atomic::AtomicBool, atomic::Ordering, mpsc::sync_channel, Arc},
    time::{Duration, Instant},
};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindowLongPtrW, SetLayeredWindowAttributes, SetWindowLongPtrW, ShowWindow, GWL_EXSTYLE, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW,
};
use winit::{
    dpi::{PhysicalPosition, PhysicalSize},
    event::Event,
    event_loop::{ControlFlow, EventLoop, EventLoopWindowTarget},
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::{Window, WindowBuilder, WindowLevel},
};

fn write_status(text: &str) {
    let dir = settings::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("framegen_status.txt"), text);
}

pub fn run(args: &[String]) -> ! {
    let code = match run_inner(args) {
        Ok(()) => {
            write_status("STOP");
            0
        }
        Err(e) => {
            write_status(&format!("ERR {e}"));
            1
        }
    };
    std::process::exit(code)
}

fn run_inner(args: &[String]) -> Result<(), String> {
    let fast = args.windows(2).any(|w| w[0] == "--quality" && w[1] == "fast");

    let game = win::find_game().ok_or("игра не найдена: сначала запустите игру")?;
    let title = win::window_title(game);
    if title.is_empty() {
        return Err("у окна игры пустой заголовок".into());
    }
    write_status("START");

    // захват окна игры
    let (tx, rx) = sync_channel(2);
    let pool: capture::Pool = Default::default();
    let closed = Arc::new(AtomicBool::new(false));
    let _capture = capture::start(&title, capture::Shared { tx, pool: pool.clone(), closed: closed.clone() })?;

    // окно-оверлей: без рамки, поверх всех, пропускает мышь и не забирает фокус
    let event_loop = EventLoop::new().map_err(|e| e.to_string())?;
    let window = Arc::new(
        WindowBuilder::new()
            .with_title("TechNoLimit FrameGen")
            .with_decorations(false)
            .with_visible(false)
            .with_active(false)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_inner_size(PhysicalSize::new(640u32, 360u32))
            .build(&event_loop)
            .map_err(|e| e.to_string())?,
    );
    let overlay = tune_window(&window)?;

    let s = settings::Settings::load();
    let pref = std::env::var("TNL_GFX").unwrap_or(s.ui_api);
    let mut gpu = gpu::Gpu::new(window.clone(), crate::pick_backends(&pref), fast)?;

    let hz = window
        .current_monitor()
        .and_then(|m| m.refresh_rate_millihertz())
        .map(|m| m / 1000)
        .unwrap_or(0);

    let mut st = Loop {
        window,
        overlay,
        game,
        rx,
        pool,
        closed,
        hz,
        visible: false,
        bounds: (0, 0, 0, 0),
        last_track: Instant::now().checked_sub(Duration::from_secs(1)).unwrap_or_else(Instant::now),
        last_stat: Instant::now(),
        cap_count: 0,
        out_count: 0,
    };

    event_loop
        .run(move |event, elwt| {
            elwt.set_control_flow(ControlFlow::Poll);
            // AboutToWait приходит и для скрытого окна, в отличие от RedrawRequested
            if let Event::AboutToWait = event {
                st.tick(elwt, &mut gpu);
            }
        })
        .map_err(|e| e.to_string())
}

/// Делает окно «невидимым» для мыши и фокуса. Возвращает HWND оверлея.
fn tune_window(window: &Window) -> Result<HWND, String> {
    let hwnd = match window.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(h)) => h.hwnd.get() as HWND,
        _ => return Err("не удалось получить окно оверлея".into()),
    };
    let _ = window.set_cursor_hittest(false);
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) as isize);
        // 2 = LWA_ALPHA: без этого слойное окно ничего не рисует
        SetLayeredWindowAttributes(hwnd, 0, 255, 2);
    }
    Ok(hwnd)
}

struct Loop {
    window: Arc<Window>,
    overlay: HWND,
    game: HWND,
    rx: std::sync::mpsc::Receiver<capture::RawFrame>,
    pool: capture::Pool,
    closed: Arc<AtomicBool>,
    hz: u32,
    visible: bool,
    bounds: (i32, i32, i32, i32),
    last_track: Instant,
    last_stat: Instant,
    cap_count: u32,
    out_count: u32,
}

impl Loop {
    fn recycle(&self, data: Vec<u8>) {
        if let Ok(mut p) = self.pool.lock() {
            if p.len() < 4 {
                p.push(data);
            }
        }
    }

    fn tick(&mut self, elwt: &EventLoopWindowTarget<()>, gpu: &mut gpu::Gpu) {
        // выход: окно игры закрыто или нажато Ctrl+Alt+G
        let hotkey = win::key_down(0x11) && win::key_down(0x12) && win::key_down(0x47);
        if self.closed.load(Ordering::SeqCst) || !win::is_alive(self.game) || hotkey {
            elwt.exit();
            return;
        }

        // берём самый свежий кадр, остальные возвращаем в пул
        let mut newest: Option<capture::RawFrame> = None;
        while let Ok(f) = self.rx.try_recv() {
            self.cap_count += 1;
            if let Some(old) = newest.replace(f) {
                self.recycle(old.data);
            }
        }
        if let Some(f) = newest {
            gpu.push_frame(&f);
            self.recycle(f.data);
        }

        if self.last_track.elapsed() >= Duration::from_millis(200) {
            self.last_track = Instant::now();
            self.track(gpu.ready());
        }
        self.stats();

        if self.visible && gpu.ready() {
            gpu.render();
            self.out_count += 1;
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Следит за окном игры: положение, размер, видимость (показываем оверлей, только когда игра на переднем плане).
    fn track(&mut self, ready: bool) {
        if let Some(b) = win::frame_bounds(self.game) {
            if b != self.bounds {
                self.bounds = b;
                self.window.set_outer_position(PhysicalPosition::new(b.0, b.1));
                let _ = self.window.request_inner_size(PhysicalSize::new(b.2.max(1) as u32, b.3.max(1) as u32));
            }
        }
        let want = ready && win::is_foreground(self.game) && !win::is_minimized(self.game);
        if want != self.visible {
            self.visible = want;
            // 4 = SW_SHOWNOACTIVATE, 0 = SW_HIDE: показываем без захвата фокуса у игры
            unsafe {
                ShowWindow(self.overlay, if want { 4 } else { 0 });
            }
        }
    }

    fn stats(&mut self) {
        let el = self.last_stat.elapsed().as_secs_f32();
        if el < 1.0 {
            return;
        }
        let cap = self.cap_count as f32 / el;
        let out = self.out_count as f32 / el;
        write_status(&format!("OK {cap:.1} {out:.1} {}", self.hz));
        self.cap_count = 0;
        self.out_count = 0;
        self.last_stat = Instant::now();
    }
}
