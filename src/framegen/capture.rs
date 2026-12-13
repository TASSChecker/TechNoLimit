//! Захват окна игры через Windows Graphics Capture (библиотека windows-capture).
use std::any::Any;
use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::Instant;
use windows_capture::{
    capture::{Context, GraphicsCaptureApiHandler},
    frame::Frame,
    graphics_capture_api::InternalCaptureControl,
    settings::{ColorFormat, CursorCaptureSettings, DrawBorderSettings, Settings},
    window::Window,
};

/// Сырой кадр: RGBA, строки с шагом `pitch` байт.
pub struct RawFrame {
    pub w: u32,
    pub h: u32,
    pub pitch: u32,
    pub data: Vec<u8>,
    pub t: Instant,
}

/// Пул буферов, чтобы не выделять по 8 МБ на каждый кадр.
pub type Pool = Arc<Mutex<Vec<Vec<u8>>>>;

#[derive(Clone)]
pub struct Shared {
    pub tx: SyncSender<RawFrame>,
    pub pool: Pool,
    pub closed: Arc<AtomicBool>,
}

struct Handler {
    sh: Shared,
}

impl GraphicsCaptureApiHandler for Handler {
    type Flags = Shared;
    type Error = Box<dyn std::error::Error + Send + Sync>;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        Ok(Self { sh: ctx.flags })
    }

    fn on_frame_arrived(
        &mut self,
        frame: &mut Frame,
        _control: InternalCaptureControl,
    ) -> Result<(), Self::Error> {
        let t = Instant::now();
        let w = frame.width();
        let h = frame.height();
        let mut buf = frame.buffer()?;
        let raw = buf.as_raw_buffer();
        let pitch = (raw.len() as u32) / h.max(1);

        let mut data = self.sh.pool.lock().ok().and_then(|mut p| p.pop()).unwrap_or_default();
        data.clear();
        data.extend_from_slice(raw);

        // если рендер не успевает, лишний кадр просто пропускаем
        if let Err(e) = self.sh.tx.try_send(RawFrame { w, h, pitch, data, t }) {
            let f = match e {
                TrySendError::Full(f) | TrySendError::Disconnected(f) => f,
            };
            if let Ok(mut p) = self.sh.pool.lock() {
                p.push(f.data);
            }
        }
        Ok(())
    }

    fn on_closed(&mut self) -> Result<(), Self::Error> {
        self.sh.closed.store(true, Ordering::SeqCst);
        Ok(())
    }
}

/// Запускает захват в отдельном потоке. Возвращённый объект нужно держать, пока нужен захват.
pub fn start(title: &str, sh: Shared) -> Result<Box<dyn Any>, String> {
    let window = Window::from_name(title).map_err(|e| format!("не удалось открыть окно игры: {e}"))?;
    let settings = Settings::new(
        window,
        CursorCaptureSettings::WithoutCursor,
        DrawBorderSettings::WithoutBorder,
        ColorFormat::Rgba8,
        sh,
    );
    Handler::start_free_threaded(settings)
        .map(|c| Box::new(c) as Box<dyn Any>)
        .map_err(|e| format!("не удалось запустить захват окна: {e}"))
}
