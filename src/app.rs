use crate::{dxvk, launcher, settings, settings::Settings, updater};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, CursorIcon, FontId, Layout, Rect, RichText, Sense, Stroke,
};
use std::process::{Child, Command};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

const BG: Color32 = Color32::from_rgb(10, 14, 12);
const CARD: Color32 = Color32::from_rgb(17, 24, 21);
const CARD_HOVER: Color32 = Color32::from_rgb(23, 33, 28);
const CARD_SEL: Color32 = Color32::from_rgb(20, 38, 29);
const ACCENT: Color32 = Color32::from_rgb(52, 210, 123);
const ACCENT_DARK: Color32 = Color32::from_rgb(27, 154, 85);
const TEXT: Color32 = Color32::from_rgb(232, 241, 236);
const MUTED: Color32 = Color32::from_rgb(127, 145, 138);
const LINE: Color32 = Color32::from_rgb(31, 43, 38);
const ERR: Color32 = Color32::from_rgb(255, 107, 107);
const ON_ACCENT: Color32 = Color32::from_rgb(4, 19, 11);

enum Msg {
    Status(String),
    Done,
    Error(String),
    Update(String, String),
}

pub struct App {
    s: Settings,
    last_saved: String,
    status: String,
    status_err: bool,
    busy: bool,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    gpu_info: String,
    update: Option<(String, String)>,
    path_msg: (bool, &'static str),
    fg_child: Option<Child>,
    fg_note: String,
    fg_note_err: bool,
    fg_last_read: Instant,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, s: Settings) -> Self {
        Self::style(&cc.egui_ctx);
        let (tx, rx) = channel();

        let gpu_info = cc
            .wgpu_render_state
            .as_ref()
            .map(|rs| {
                let i = rs.adapter.get_info();
                format!("{:?} · {}", i.backend, i.name)
            })
            .unwrap_or_else(|| "неизвестно".into());

        let (t, c) = (tx.clone(), cc.egui_ctx.clone());
        std::thread::spawn(move || {
            if let Some((v, u)) = updater::check() {
                let _ = t.send(Msg::Update(v, u));
                c.request_repaint();
            }
        });

        let path_msg = settings::validate_game_path(&s.game_path);
        let last_saved = serde_json::to_string(&s).unwrap_or_default();
        Self {
            s,
            last_saved,
            status: "Готово к запуску".into(),
            status_err: false,
            busy: false,
            tx,
            rx,
            gpu_info,
            update: None,
            path_msg,
            fg_child: None,
            fg_note: "Работает через захват окна. Нужен Vulkan (DXVK) или оконный режим игры.".into(),
            fg_note_err: false,
            fg_last_read: Instant::now(),
        }
    }

    fn style(ctx: &egui::Context) {
        let mut v = egui::Visuals::dark();
        v.panel_fill = BG;
        v.window_fill = BG;
        v.extreme_bg_color = Color32::from_rgb(14, 20, 17);
        v.hyperlink_color = ACCENT;
        v.selection.bg_fill = ACCENT_DARK;
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        let r = egui::Rounding::same(10.0);
        for w in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
        ] {
            w.rounding = r;
            w.fg_stroke = Stroke::new(1.0, TEXT);
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
        v.widgets.inactive.bg_fill = CARD;
        v.widgets.inactive.weak_bg_fill = CARD;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, LINE);
        v.widgets.hovered.bg_fill = CARD_HOVER;
        v.widgets.hovered.weak_bg_fill = CARD_HOVER;
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT);
        v.widgets.active.bg_fill = CARD_SEL;
        v.widgets.active.weak_bg_fill = CARD_SEL;
        v.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
        ctx.set_visuals(v);

        let mut st = (*ctx.style()).clone();
        st.spacing.item_spacing = vec2(10.0, 8.0);
        st.spacing.button_padding = vec2(14.0, 8.0);
        ctx.set_style(st);
    }

    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Status(t) => {
                    self.status = t;
                    self.status_err = false;
                }
                Msg::Done => {
                    self.busy = false;
                    self.status = "Игра запущена. Приятной игры!".into();
                    self.status_err = false;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                }
                Msg::Error(e) => {
                    self.busy = false;
                    self.status = format!("Ошибка: {e}");
                    self.status_err = true;
                }
                Msg::Update(v, u) => self.update = Some((v, u)),
            }
        }
    }

    fn fail(&mut self, text: &str) {
        self.status = text.into();
        self.status_err = true;
    }

    fn play(&mut self, ctx: &egui::Context) {
        let (ok, msg) = settings::validate_game_path(&self.s.game_path);
        if !ok {
            return self.fail(msg);
        }
        if self.s.nickname.trim().is_empty() {
            return self.fail("Введите ник.");
        }
        if self.s.server_host.trim().is_empty() {
            return self.fail("Укажите адрес сервера и порт.");
        }
        let port: u16 = match self.s.server_port.parse() {
            Ok(p) if p > 0 => p,
            _ => return self.fail("Некорректный порт."),
        };

        self.busy = true;
        self.status = "Подготовка…".into();
        self.status_err = false;

        let s = self.s.clone();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let report = |t: String| {
                let _ = tx.send(Msg::Status(t));
                ctx.request_repaint();
            };
            let r = run(&s, port, &report);
            let _ = tx.send(match r {
                Ok(()) => Msg::Done,
                Err(e) => Msg::Error(e),
            });
            ctx.request_repaint();
        });
    }

    fn start_update(&mut self, ctx: &egui::Context, url: String) {
        self.status = "Скачивание обновления…".into();
        self.status_err = false;
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || match updater::apply(&url) {
            Ok(()) => std::process::exit(0),
            Err(e) => {
                let _ = tx.send(Msg::Error(format!("не удалось обновиться: {e}")));
                ctx.request_repaint();
            }
        });
    }

    // ---------- фреймген ----------

    fn toggle_framegen(&mut self) {
        if let Some(mut c) = self.fg_child.take() {
            let _ = c.kill();
            let _ = c.wait();
            self.fg_note = "Фреймген выключен.".into();
            self.fg_note_err = false;
            return;
        }
        if crate::win::find_game().is_none() {
            self.fg_note = "Игра не запущена. Сначала нажмите «ИГРАТЬ».".into();
            self.fg_note_err = true;
            return;
        }
        let exe = match std::env::current_exe() {
            Ok(p) => p,
            Err(e) => {
                self.fg_note = format!("Ошибка: {e}");
                self.fg_note_err = true;
                return;
            }
        };
        let _ = std::fs::remove_file(settings::data_dir().join("framegen_status.txt"));
        match Command::new(exe).arg("--framegen").arg("--quality").arg(&self.s.fg_quality).spawn() {
            Ok(c) => {
                self.fg_child = Some(c);
                self.fg_note = "Запуск…".into();
                self.fg_note_err = false;
                self.fg_last_read = Instant::now();
            }
            Err(e) => {
                self.fg_note = format!("Не удалось запустить: {e}");
                self.fg_note_err = true;
            }
        }
    }

    fn fg_poll(&mut self, ctx: &egui::Context) {
        let Some(c) = self.fg_child.as_mut() else { return };
        match c.try_wait() {
            Ok(Some(_)) | Err(_) => {
                self.fg_child = None;
                let (t, e) = fg_status_text();
                self.fg_note = t;
                self.fg_note_err = e;
            }
            Ok(None) => {
                if self.fg_last_read.elapsed() >= Duration::from_secs(1) {
                    self.fg_last_read = Instant::now();
                    let (t, e) = fg_status_text();
                    self.fg_note = t;
                    self.fg_note_err = e;
                }
                ctx.request_repaint_after(Duration::from_secs(1));
            }
        }
    }

    fn framegen_panel(&mut self, ui: &mut egui::Ui, pos: egui::Pos2, width: f32) {
        let area = Rect::from_min_size(pos, vec2(width, 200.0));
        ui.allocate_ui_at_rect(area, |ui| {
            ui.set_width(width);
            ui.label(RichText::new("ФРЕЙМГЕН").size(11.0).color(MUTED));
            let on = self.fg_child.is_some();
            let (label, fill, col) = if on {
                ("Выключить фреймген", ACCENT, ON_ACCENT)
            } else {
                ("Включить фреймген", CARD, TEXT)
            };
            let btn = egui::Button::new(RichText::new(label).size(14.0).color(col))
                .fill(fill)
                .min_size(vec2(width, 40.0));
            if ui.add(btn).clicked() {
                self.toggle_framegen();
            }
            ui.horizontal(|ui| {
                ui.label(RichText::new("Режим:").size(12.0).color(MUTED));
                for (id, text) in [("fast", "Быстро"), ("high", "Качество")] {
                    let r = ui.add_enabled(!on, egui::SelectableLabel::new(self.s.fg_quality == id, text));
                    if r.clicked() {
                        self.s.fg_quality = id.into();
                    }
                }
            });
            ui.label(
                RichText::new(&self.fg_note)
                    .size(11.5)
                    .color(if self.fg_note_err { ERR } else { MUTED }),
            );
            ui.label(RichText::new("Выключить: Ctrl+Alt+G").size(11.0).color(MUTED));
        });
    }

    // ---------- UI ----------

    fn hero(&mut self, ui: &mut egui::Ui) {
        let rect = ui.max_rect();
        let p = ui.painter().clone();

        let (top, bot) = (Color32::from_rgb(15, 43, 29), Color32::from_rgb(6, 9, 8));
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(rect.left_top(), top);
        mesh.colored_vertex(rect.right_top(), top);
        mesh.colored_vertex(rect.right_bottom(), bot);
        mesh.colored_vertex(rect.left_bottom(), bot);
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        p.add(egui::Shape::mesh(mesh));

        // свечение (имитация радиального градиента)
        let glow = |c: egui::Pos2, r0: f32, n: u32| {
            for i in 0..n {
                let r = r0 - i as f32 * (r0 / n as f32);
                p.circle_filled(c, r, Color32::from_rgba_unmultiplied(52, 210, 123, 6));
            }
        };
        glow(rect.left_top() + vec2(30.0, 40.0), 300.0, 18);
        glow(rect.right_bottom() + vec2(20.0, 20.0), 220.0, 14);

        let (lx, ly) = (rect.min.x + 36.0, rect.min.y + 170.0);
        p.rect_filled(Rect::from_min_size(pos2(lx, ly), vec2(54.0, 54.0)), 16.0, ACCENT);
        p.text(pos2(lx + 27.0, ly + 27.0), Align2::CENTER_CENTER, "TNL", FontId::proportional(20.0), ON_ACCENT);
        p.text(pos2(lx, ly + 76.0), Align2::LEFT_TOP, "TECHNOLIMIT", FontId::proportional(32.0), Color32::WHITE);
        p.text(pos2(lx, ly + 114.0), Align2::LEFT_TOP, "LAUNCHER", FontId::proportional(32.0), ACCENT);
        p.text(
            pos2(lx, ly + 166.0),
            Align2::LEFT_TOP,
            "для GreenTech RolePlay",
            FontId::proportional(14.0),
            MUTED,
        );

        self.framegen_panel(ui, pos2(lx, rect.min.y + 366.0), rect.width() - 72.0);

        let area = Rect::from_min_size(pos2(lx, rect.max.y - 118.0), vec2(rect.width() - 60.0, 100.0));
        ui.allocate_ui_at_rect(area, |ui| {
            ui.horizontal(|ui| {
                ui.hyperlink_to("ВКонтакте", "https://vk.com/greentech_rp");
                ui.hyperlink_to("Discord", "https://discord.com/invite/h8YScu5xEC");
                ui.hyperlink_to("Сайт", "https://greentech-rp.com/");
            });
            ui.label(
                RichText::new(format!("Интерфейс: {}", self.gpu_info))
                    .size(11.0)
                    .color(MUTED),
            );
            ui.label(
                RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                    .size(11.0)
                    .color(MUTED),
            );
        });
    }

    fn main_ui(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let w = ui.available_width();
        let sp = ui.spacing().item_spacing.x;

        // верхняя панель: перетаскивание, обновление, кнопки окна
        let top = Rect::from_min_size(ui.cursor().min, vec2(w, 44.0));
        let drag = ui.interact(top, egui::Id::new("drag-bar"), Sense::drag());
        if drag.drag_started() {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        ui.allocate_ui(vec2(w, 44.0), |ui| {
            ui.horizontal_centered(|ui| {
                if let Some((v, url)) = self.update.clone() {
                    ui.label(RichText::new(format!("Доступна версия {v}")).color(ACCENT).size(12.0));
                    if ui.button("Обновить").clicked() {
                        self.start_update(ctx, url);
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(egui::Button::new("X").frame(false).min_size(vec2(32.0, 26.0))).clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    if ui.add(egui::Button::new("_").frame(false).min_size(vec2(32.0, 26.0))).clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                    }
                });
            });
        });

        // папка с игрой
        section(ui, "ПАПКА С ИГРОЙ");
        ui.horizontal(|ui| {
            let mut shown = self.s.game_path.clone();
            ui.add_sized(
                [ui.available_width() - 110.0, 38.0],
                egui::TextEdit::singleline(&mut shown)
                    .interactive(false)
                    .hint_text("Папка, где лежит gta_sa.exe")
                    .margin(vec2(10.0, 9.0)),
            );
            if ui.add_sized([100.0, 38.0], egui::Button::new("Обзор…")).clicked() {
                if let Some(p) = rfd::FileDialog::new().set_title("Папка с GreenTech").pick_folder() {
                    self.s.game_path = p.to_string_lossy().into_owned();
                    self.path_msg = settings::validate_game_path(&self.s.game_path);
                }
            }
        });
        ui.label(
            RichText::new(self.path_msg.1)
                .size(12.0)
                .color(if self.path_msg.0 { ACCENT } else { MUTED }),
        );

        // игрок и сервер
        section(ui, "ИГРОК И СЕРВЕР");
        let avail = w - 2.0 * sp;
        ui.horizontal(|ui| {
            let m = vec2(10.0, 9.0);
            ui.add_sized(
                [avail * 0.30, 38.0],
                egui::TextEdit::singleline(&mut self.s.nickname).hint_text("Ник").margin(m),
            );
            ui.add_sized(
                [avail * 0.46, 38.0],
                egui::TextEdit::singleline(&mut self.s.server_host)
                    .hint_text("Адрес сервера")
                    .margin(m),
            );
            ui.add_sized(
                [avail * 0.24, 38.0],
                egui::TextEdit::singleline(&mut self.s.server_port).hint_text("Порт").margin(m),
            );
        });
        self.s.server_port.retain(|c| c.is_ascii_digit());

        // графика игры
        section(ui, "ГРАФИКА ИГРЫ");
        let cw = (w - sp) / 2.0;
        ui.horizontal(|ui| {
            if card(ui, cw, self.s.renderer == "dx9", "DirectX 9", "Стандартный рендер игры") {
                self.s.renderer = "dx9".into();
            }
            if card(ui, cw, self.s.renderer == "vulkan", "Vulkan (DXVK)", "Авто-установка, больше FPS") {
                self.s.renderer = "vulkan".into();
            }
        });

        // производительность
        section(ui, "РЕЖИМ ПРОИЗВОДИТЕЛЬНОСТИ");
        let cw3 = (w - 2.0 * sp) / 3.0;
        ui.horizontal(|ui| {
            for (id, title, sub) in [
                ("fps", "Макс. FPS", "Без лимита, High"),
                ("balanced", "Баланс", "Лимит 120 FPS"),
                ("eco", "Тихий", "Лимит 60 FPS"),
            ] {
                if card(ui, cw3, self.s.profile == id, title, sub) {
                    self.s.profile = id.into();
                }
            }
        });
        ui.label(
            RichText::new("Лимит FPS работает в режиме Vulkan (DXVK). Приоритет процесса - всегда.")
                .size(11.0)
                .color(MUTED),
        );

        // графика самого лаунчера
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Рендер лаунчера:").size(12.0).color(MUTED));
            for (id, label) in [("auto", "Авто"), ("vulkan", "Vulkan"), ("dx12", "DirectX 12")] {
                if ui.add(egui::SelectableLabel::new(self.s.ui_api == id, label)).clicked() {
                    self.s.ui_api = id.into();
                }
            }
        });
        ui.label(
            RichText::new(format!("Сейчас: {}. Смена применится после перезапуска.", self.gpu_info))
                .size(11.0)
                .color(MUTED),
        );

        // низ: статус, прогресс, кнопка
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.add_space(26.0);
            let bw = ui.available_width();
            let (rect, resp) = ui.allocate_exact_size(vec2(bw, 56.0), Sense::click());
            let enabled = !self.busy;
            if enabled && resp.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            let p = ui.painter();
            if enabled {
                for i in 1..=6 {
                    p.rect_filled(
                        rect.expand(i as f32 * 2.5),
                        14.0 + i as f32 * 2.5,
                        Color32::from_rgba_unmultiplied(52, 210, 123, 9),
                    );
                }
            }
            let fill = if !enabled {
                Color32::from_rgb(30, 90, 60)
            } else if resp.hovered() {
                Color32::from_rgb(86, 228, 150)
            } else {
                ACCENT
            };
            p.rect_filled(rect, 14.0, fill);
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                if enabled { "ИГРАТЬ" } else { "ПОДОЖДИТЕ…" },
                FontId::proportional(18.0),
                ON_ACCENT,
            );
            if enabled && resp.clicked() {
                self.play(ctx);
            }

            ui.add_space(14.0);
            let (pr, _) = ui.allocate_exact_size(vec2(bw, 4.0), Sense::hover());
            let p = ui.painter();
            p.rect_filled(pr, 2.0, Color32::from_rgb(26, 36, 32));
            if self.busy {
                let t = ui.input(|i| i.time) as f32;
                let phase = (t * 0.9) % 1.3 - 0.3;
                let x0 = (pr.min.x + phase * pr.width()).max(pr.min.x);
                let x1 = (pr.min.x + (phase + 0.3) * pr.width()).min(pr.max.x);
                if x1 > x0 {
                    p.rect_filled(Rect::from_min_max(pos2(x0, pr.min.y), pos2(x1, pr.max.y)), 2.0, ACCENT);
                }
                ctx.request_repaint();
            }
            ui.add_space(8.0);
            ui.label(
                RichText::new(&self.status)
                    .size(12.5)
                    .color(if self.status_err { ERR } else { MUTED }),
            );
        });
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll(ctx);
        self.fg_poll(ctx);

        egui::SidePanel::left("hero")
            .exact_width(330.0)
            .resizable(false)
            .frame(egui::Frame::none())
            .show(ctx, |ui| self.hero(ui));

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG).inner_margin(egui::Margin::symmetric(30.0, 0.0)))
            .show(ctx, |ui| self.main_ui(ui, ctx));

        ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::new("border")))
            .rect_stroke(ctx.screen_rect().shrink(0.5), 0.0, Stroke::new(1.0, LINE));

        // автосохранение настроек
        if let Ok(now) = serde_json::to_string(&self.s) {
            if now != self.last_saved {
                self.s.save();
                self.last_saved = now;
            }
        }
    }
}

/// Читает статус, который пишет процесс фреймгена, и превращает его в текст для интерфейса.
fn fg_status_text() -> (String, bool) {
    let t = std::fs::read_to_string(settings::data_dir().join("framegen_status.txt")).unwrap_or_default();
    let t = t.trim();
    if let Some(e) = t.strip_prefix("ERR ") {
        return (format!("Ошибка: {e}"), true);
    }
    if t == "STOP" {
        return ("Фреймген остановлен.".into(), false);
    }
    if let Some(r) = t.strip_prefix("OK ") {
        let v: Vec<f32> = r.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        if v.len() == 3 {
            let (cap, out, hz) = (v[0], v[1], v[2]);
            let mut s = format!("Игра: {cap:.0} к/с, на экране: {out:.0} к/с (монитор {hz:.0} Гц).");
            if hz > 0.0 && cap >= hz * 0.9 {
                s.push_str(" Игра уже выдаёт почти частоту монитора: фреймген не нужен.");
            }
            return (s, false);
        }
    }
    ("Запуск…".into(), false)
}

fn run(s: &Settings, port: u16, report: &dyn Fn(String)) -> Result<(), String> {
    let profile = launcher::Profile::get(&s.profile);
    if s.renderer == "vulkan" {
        dxvk::ensure_installed(&s.game_path, profile.fps, report)?;
    } else {
        dxvk::uninstall(&s.game_path);
    }
    report("Запуск игры…".into());
    launcher::start(s, port, &profile)
}

fn section(ui: &mut egui::Ui, text: &str) {
    ui.add_space(12.0);
    ui.label(RichText::new(text).size(11.0).color(MUTED));
}

fn card(ui: &mut egui::Ui, w: f32, selected: bool, title: &str, sub: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 58.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let fill = if selected {
        CARD_SEL
    } else if resp.hovered() {
        CARD_HOVER
    } else {
        CARD
    };
    let p = ui.painter();
    p.rect(rect, 12.0, fill, Stroke::new(1.0, if selected { ACCENT } else { LINE }));
    p.text(rect.min + vec2(14.0, 11.0), Align2::LEFT_TOP, title, FontId::proportional(15.0), TEXT);
    p.text(rect.min + vec2(14.0, 33.0), Align2::LEFT_TOP, sub, FontId::proportional(11.5), MUTED);
    resp.clicked()
}
