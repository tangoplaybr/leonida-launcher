//! The launcher's window: started with no options (a double click). Finds the
//! runners, shows what FasterMP will do with each, and runs the same steps as the
//! console (`act`) on a worker thread.
//!
//! LEONIDA 20/12: o visual é o do site (leonidarp.com.br): a arte da capa ao fundo, o logo,
//! pêssego sobre quase preto, cantos retos, Anton e Inter (`launcher/arte/`, as mesmas
//! do site; fontes sob a SIL Open Font License, ver `arte/LICENCAS.txt`).

use crate::{
    Act, Americas, Installed, Profile, act, describe, discover, env_path, installed, json,
    last_start_problem, move_strays, plan,
    runners::{self, Family, Found},
    save_profile,
};
use eframe::egui::{
    self, Align2, Color32, FontId, Mesh, Painter, Rect, Response, Sense, Shape, Stroke,
    StrokeKind, Ui, UiBuilder, pos2, vec2,
};
use std::{
    path::{Path, PathBuf},
    process::ExitCode,
    sync::mpsc::{Receiver, Sender, channel},
    time::Instant,
};

// LEONIDA 20/12: a paleta do site: fundo quase preto, creme, pêssego.
const BG: Color32 = Color32::from_rgb(0x10, 0x11, 0x17);
const CREAM: Color32 = Color32::from_rgb(0xfa, 0xf2, 0xe6);
const ACCENT: Color32 = Color32::from_rgb(0xff, 0xa7, 0x6d);
const ACCENT_HOT: Color32 = Color32::from_rgb(0xff, 0xc3, 0x98);
const ROSE: Color32 = Color32::from_rgb(0xf9, 0x62, 0x8f);
const INK: Color32 = Color32::from_rgb(0x1a, 0x11, 0x15);
const GREEN: Color32 = Color32::from_rgb(0x7d, 0xe3, 0xa0);
const AMBER: Color32 = Color32::from_rgb(0xff, 0xc9, 0x6b);
const RED: Color32 = Color32::from_rgb(0xff, 0x6b, 0x6b);
const DIM: Color32 = Color32::from_rgb(0xb1, 0xad, 0xb4);

const ANTON: &[u8] = include_bytes!("../arte/Anton-Regular.ttf");
const INTER: &[u8] = include_bytes!("../arte/Inter-Regular.ttf");
const INTER_FORTE: &[u8] = include_bytes!("../arte/Inter-Bold.ttf");
const CAPA: &[u8] = include_bytes!("../arte/capa.jpg");
const LOGO: &[u8] = include_bytes!("../arte/logo.png");
const ICONE: &[u8] = include_bytes!("../arte/icone.png");

/// As imagens da janela, já na placa de vídeo.
struct Arte {
    capa: egui::TextureHandle,
    logo: egui::TextureHandle,
}

fn pixels(bytes: &[u8]) -> Option<([usize; 2], Vec<u8>)> {
    let im = image::load_from_memory(bytes).ok()?.to_rgba8();
    Some(([im.width() as usize, im.height() as usize], im.into_raw()))
}

impl Arte {
    /// Sem alguma imagem a janela abre do mesmo jeito, só com o fundo liso.
    fn carregar(ctx: &egui::Context) -> Option<Arte> {
        let textura = |nome: &str, bytes: &[u8]| {
            let (tamanho, rgba) = pixels(bytes)?;
            Some(ctx.load_texture(
                nome,
                egui::ColorImage::from_rgba_unmultiplied(tamanho, &rgba),
                egui::TextureOptions::LINEAR,
            ))
        };
        Some(Arte { capa: textura("capa", CAPA)?, logo: textura("logo", LOGO)? })
    }
}

/// Inter no texto, Anton nos títulos; as fontes do egui ficam de reserva (letras que as
/// nossas não têm, e a de largura fixa do registro).
fn fontes(ctx: &egui::Context) {
    use egui::{FontData, FontDefinitions, FontFamily};
    let mut f = FontDefinitions::default();
    for (nome, bytes) in [("anton", ANTON), ("inter", INTER), ("inter-forte", INTER_FORTE)] {
        f.font_data.insert(nome.to_owned(), std::sync::Arc::new(FontData::from_static(bytes)));
    }
    let reserva = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    f.families.entry(FontFamily::Proportional).or_default().insert(0, "inter".to_owned());
    for nome in ["anton", "inter-forte"] {
        let mut lista = vec![nome.to_owned()];
        lista.extend(reserva.iter().cloned());
        f.families.insert(FontFamily::Name(nome.into()), lista);
    }
    ctx.set_fonts(f);
}

fn anton(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name("anton".into()))
}

fn forte(size: f32) -> FontId {
    FontId::new(size, egui::FontFamily::Name("inter-forte".into()))
}

fn linha() -> Color32 {
    Color32::from_white_alpha(31)
}

struct Row {
    found: Found,
    family: Result<Family, String>,
}

enum Msg {
    Found(Vec<Row>),
    Done(Act, Result<(), String>),
}

struct App {
    local: PathBuf,
    adjacent: PathBuf,
    settings: PathBuf,
    a: Americas,
    profile: Profile,
    rows: Vec<Row>,
    chosen: Option<usize>,
    scanning: bool,
    busy: Option<Act>,
    lines: Vec<String>,
    status: Option<(bool, String)>,
    lines_rx: Receiver<String>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    shown: Option<Result<Shown, String>>,
    started: Instant,
    close_at: Option<Instant>,
    arte: Option<Arte>,
}

/// What the chosen runner's plan says, for the window.
#[derive(Clone)]
struct Shown {
    game: PathBuf,
    folder: PathBuf,
    installed: Installed,
    note: Option<&'static str>,
    hidden: usize,
    /// What went wrong at the last start, from the host's log.
    problem: Option<String>,
    /// The folder of FasterMP files this runner doesn't read, if any.
    stray: Option<PathBuf>,
}

pub fn run() -> ExitCode {
    hide_own_console();
    let Some(local) = env_path("LOCALAPPDATA") else {
        return ExitCode::FAILURE;
    };
    let adjacent = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_owned))
        .unwrap_or_default();
    let settings = local.join("LeonidaLauncher/settings.json");
    let profile = json::<Profile>(&settings).unwrap_or_default();
    let (lines_tx, lines_rx) = channel();
    *crate::SINK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(lines_tx);
    // LEONIDA 20/12: confere se há launcher novo (plano 010, fase 3).
    crate::auto::comecar();
    let (tx, rx) = channel();
    let a = Americas::load(local.join("AmericasLauncher"));
    let mut app = App {
        local,
        adjacent,
        settings,
        a,
        profile,
        rows: Vec::new(),
        chosen: None,
        scanning: false,
        busy: None,
        lines: Vec::new(),
        status: None,
        lines_rx,
        tx,
        rx,
        shown: None,
        started: Instant::now(),
        close_at: None,
        arte: None,
    };
    app.scan();
    let options = eframe::NativeOptions {
        viewport: {
            let v = egui::ViewportBuilder::default()
                .with_title("Launcher Leonida RP")
                .with_inner_size([980.0, 640.0])
                .with_min_inner_size([900.0, 600.0]);
            match pixels(ICONE) {
                Some(([w, h], rgba)) => v.with_icon(egui::IconData { rgba, width: w as u32, height: h as u32 }),
                None => v,
            }
        },
        ..Default::default()
    };
    match eframe::run_native(
        "Launcher Leonida RP",
        options,
        Box::new(|cc| {
            let mut visual = egui::Visuals::dark();
            visual.selection.bg_fill = ACCENT.gamma_multiply(0.35);
            visual.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT);
            cc.egui_ctx.set_visuals(visual);
            fontes(&cc.egui_ctx);
            app.arte = Arte::carregar(&cc.egui_ctx);
            Ok(Box::new(app))
        }),
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

/// A double-clicked console program gets a console of its own: close it. One
/// started from a command prompt keeps the prompt's.
fn hide_own_console() {
    use windows_sys::Win32::System::Console::{FreeConsole, GetConsoleProcessList};
    let mut ids = [0u32; 4];
    // SAFETY: fills at most 4 ids.
    unsafe {
        if GetConsoleProcessList(ids.as_mut_ptr(), ids.len() as u32) <= 1 {
            FreeConsole();
        }
    }
}

/// The Windows file picker for one program.
fn pick_file(title: &str) -> Option<PathBuf> {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    let filter: Vec<u16> = "Programas (*.exe)\0*.exe\0Qualquer arquivo da pasta\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title: Vec<u16> = title.encode_utf16().chain([0]).collect();
    let mut buf = vec![0u16; 2048];
    // SAFETY: all pointers outlive the call; the struct is zeroed first.
    let ok = unsafe {
        let mut ofn: OPENFILENAMEW = std::mem::zeroed();
        ofn.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        ofn.lpstrFilter = filter.as_ptr();
        ofn.lpstrFile = buf.as_mut_ptr();
        ofn.nMaxFile = buf.len() as u32;
        ofn.lpstrTitle = title.as_ptr();
        ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
        GetOpenFileNameW(&mut ofn)
    };
    if ok == 0 {
        return None;
    }
    let n = buf.iter().position(|c| *c == 0)?;
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..n])))
}

impl App {
    fn scan(&mut self) {
        self.scanning = true;
        let (a, adjacent, last, tx) = (
            self.a.clone(),
            self.adjacent.clone(),
            self.profile.larp.clone(),
            self.tx.clone(),
        );
        std::thread::spawn(move || {
            let mut found = discover(&a, &adjacent);
            if let Some(last) = last.filter(|p| p.is_file()) {
                runners::push(&mut found, last, "your last choice", None);
            }
            let rows = found
                .into_iter()
                .map(|found| Row {
                    family: runners::family(&found.exe),
                    found,
                })
                .collect();
            let _ = tx.send(Msg::Found(rows));
        });
    }

    fn founds(&self) -> Vec<Found> {
        self.rows.iter().map(|r| r.found.clone()).collect()
    }

    fn profile_for_choice(&self) -> Profile {
        let mut p = self.profile.clone();
        p.larp = self.chosen.map(|i| self.rows[i].found.exe.clone());
        p
    }

    fn refresh(&mut self) {
        let p = self.profile_for_choice();
        self.shown = self.chosen.map(|_| {
            plan(p, &self.a, &self.local, &self.founds()).map(|sel| Shown {
                installed: installed(&sel),
                problem: last_start_problem(&sel),
                stray: crate::strays(&sel).first().and_then(|f| f.parent()).map(Path::to_owned),
                game: sel.game,
                folder: sel.host_dir,
                note: sel.family.note(),
                hidden: sel.hidden.len(),
            })
        });
    }

    /// Keeps the runner picked (and the game), so the next start shows the same
    /// one: a runner we can't start was forgotten before, and showed "not yet".
    fn remember(&mut self) {
        let p = self.profile_for_choice();
        if p.larp.is_some() && p.larp != self.profile.larp {
            self.profile.larp = p.larp;
        }
        if let Err(e) = save_profile(&self.profile, &self.settings) {
            self.lines.push(format!("Não deu para guardar a sua escolha: {e}"));
        }
    }

    fn start(&mut self, what: Act) {
        let p = self.profile_for_choice();
        if what != Act::OpenMods {
            self.remember();
        }
        self.busy = Some(what);
        self.status = None;
        self.lines.clear();
        let (a, local, founds, tx) = (
            self.a.clone(),
            self.local.clone(),
            self.founds(),
            self.tx.clone(),
        );
        std::thread::spawn(move || {
            let r = plan(p, &a, &local, &founds).and_then(|sel| {
                if what != Act::OpenMods {
                    describe(&sel);
                }
                act(&sel, what)
            });
            let _ = tx.send(Msg::Done(what, r));
        });
    }

    fn take_messages(&mut self, ctx: &egui::Context) {
        while let Ok(line) = self.lines_rx.try_recv() {
            self.lines.extend(line.lines().map(traduz));
        }
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Found(rows) => {
                    self.scanning = false;
                    self.rows = rows;
                    let last = self.profile.larp.clone();
                    self.chosen = self
                        .rows
                        .iter()
                        .position(|r| Some(&r.found.exe) == last.as_ref())
                        .or_else(|| {
                            self.rows
                                .iter()
                                .position(|r| r.family.as_ref().is_ok_and(|f| f.loads_mods()))
                        })
                        .or((!self.rows.is_empty()).then_some(0));
                    self.refresh();
                    // For our own tests: press a button once the list is in.
                    if let Ok(press) = std::env::var("SIXM_LAUNCHER_TEST_PRESS")
                        && matches!(&self.shown, Some(Ok(_)))
                        && self.busy.is_none()
                    {
                        match press.as_str() {
                            "install" => self.start(Act::Install),
                            "play" => self.start(Act::Play),
                            _ => {}
                        }
                    }
                }
                Msg::Done(what, r) => {
                    self.busy = None;
                    self.status = Some(match r {
                        Ok(()) if what == Act::Play => {
                            self.close_at =
                                Some(Instant::now() + std::time::Duration::from_secs(6));
                            (
                                true,
                                "O jogo está abrindo. No jogo, aperte F8 e entre no Leonida RP Brasil.".into(),
                            )
                        }
                        Ok(()) if what == Act::Install => (
                            true,
                            "Tudo instalado. Jogue por aqui ou pelo seu launcher de sempre.".into(),
                        ),
                        Ok(()) => (true, "Aberta.".into()),
                        Err(e) => (false, traduz(&e)),
                    });
                    self.refresh();
                }
            }
        }
        // LEONIDA 20/12: launcher novo esperando e nada em andamento: troca (e reabre, se
        // a janela não está para fechar sozinha depois do JOGAR).
        if self.busy.is_none() && crate::auto::trocar_se_pronto(self.close_at.is_none()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if self.close_at.is_some_and(|t| Instant::now() >= t) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.take_messages(&ctx);
        let t = self.started.elapsed().as_secs_f32();
        let full = ui.max_rect();
        let painter = ui.painter().clone();
        backdrop(&painter, full, self.arte.as_ref());
        title(&painter, full, self.arte.as_ref());

        let card = Rect::from_min_size(
            full.min + vec2(28.0, 118.0),
            vec2((full.width() * 0.58).min(620.0), full.height() - 146.0),
        );
        painter.rect_filled(card, 3.0, Color32::from_rgba_unmultiplied(16, 17, 23, 236));
        painter.rect_stroke(card, 3.0, Stroke::new(1.0, linha()), StrokeKind::Inside);
        // O fio do degradê do título do site, no alto do cartão.
        hgrad(
            &painter,
            Rect::from_min_size(card.min, vec2(card.width(), 2.0)),
            &[(0.0, Color32::from_rgb(0xff, 0xd2, 0x9a)), (0.5, ACCENT), (1.0, ROSE)],
        );
        let inner = card.shrink(18.0);
        ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| self.card(ui, t));
        ctx.request_repaint_after(std::time::Duration::from_millis(33));
    }
}

impl App {
    fn card(&mut self, ui: &mut Ui, t: f32) {
        let w = ui.available_width();
        ui.horizontal(|ui| {
            let (fio, _) = ui.allocate_exact_size(vec2(26.0, 16.0), Sense::hover());
            ui.painter().line_segment(
                [pos2(fio.left(), fio.center().y), pos2(fio.right(), fio.center().y)],
                Stroke::new(1.0, ACCENT),
            );
            label_forte(ui, &spaced("PROGRAMAS DO JOGO"), 11.0, ACCENT);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if small_button(ui, "Procurar de novo").clicked() && !self.scanning {
                    self.scan();
                }
                if small_button(ui, "+ Adicionar").clicked()
                    && let Some(file) =
                        pick_file("Escolha o programa que abre o seu jogo, ou qualquer arquivo da pasta dele")
                {
                    let exe = match runners::resolve_pick(&file) {
                        Ok(exe) => exe,
                        Err(e) => {
                            self.status = Some((false, e));
                            return;
                        }
                    };
                    let mut found = self.founds();
                    runners::push(&mut found, exe.clone(), "picked by you", None);
                    if !self.rows.iter().any(|r| r.found.exe == exe) {
                        self.rows.push(Row {
                            family: runners::family(&exe),
                            found: found.pop().expect("just pushed"),
                        });
                    }
                    self.chosen = self.rows.iter().position(|r| r.found.exe == exe);
                    self.remember();
                    self.refresh();
                }
            });
        });
        ui.add_space(6.0);

        let list_h = 196.0;
        egui::ScrollArea::vertical()
            .max_height(list_h)
            .min_scrolled_height(list_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.scanning && self.rows.is_empty() {
                    let dots = ".".repeat(1 + (t * 3.0) as usize % 3);
                    label(ui, &format!("Procurando neste PC{dots}"), 14.0, DIM);
                }
                if !self.scanning && self.rows.is_empty() {
                    label(ui, "Nada encontrado ainda. Aperte \"+ Adicionar\" e escolha o programa que abre o seu jogo.", 14.0, DIM);
                }
                let mut clicked = None;
                for (i, row) in self.rows.iter().enumerate() {
                    if runner_row(ui, w - 14.0, row, self.chosen == Some(i)).clicked() {
                        clicked = Some(i);
                    }
                }
                if let Some(i) = clicked {
                    self.chosen = Some(i);
                    self.remember();
                    self.refresh();
                }
            });
        ui.add_space(10.0);

        // The game and where FasterMP goes.
        match self.shown.clone() {
            Some(Ok(s)) => {
                ui.horizontal(|ui| {
                    label_forte(ui, "JOGO", 11.0, ACCENT);
                    label(ui, &short(&s.game, 62), 12.0, DIM);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if small_button(ui, "Trocar").clicked()
                            && let Some(g) = pick_file("Escolha o game_scarlett_master.exe")
                        {
                            self.profile.game = Some(g);
                            self.refresh();
                        }
                    });
                });
                ui.horizontal(|ui| {
                    label_forte(ui, "FASTERMP", 11.0, ACCENT);
                    label(ui, &short(&s.folder, 50), 12.0, DIM);
                    let (text, color) = match s.installed {
                        Installed::Yes => ("instalado".to_owned(), GREEN),
                        Installed::Missing(f) => (format!("falta {f}"), AMBER),
                        Installed::No => ("ainda não".to_owned(), AMBER),
                    };
                    label(ui, &text, 12.0, color);
                });
                if let Some(stray) = s.stray.as_ref().filter(|_| s.installed != Installed::Yes) {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(format!(
                                "O FasterMP está em {}, pasta de onde este programa não carrega mods.",
                                short(stray, 48)
                            ))
                            .size(12.0)
                            .color(AMBER),
                        )
                        .wrap(),
                    );
                    if small_button(ui, "Mover para a pasta certa").clicked() {
                        let p = self.profile_for_choice();
                        let r = plan(p, &self.a, &self.local, &self.founds())
                            .and_then(|sel| move_strays(&sel));
                        self.status = Some((r.is_ok(), r.unwrap_or_else(|e| e)));
                        self.refresh();
                    }
                }
                if let Some(problem) = &s.problem {
                    ui.add(
                        egui::Label::new(egui::RichText::new(problem).size(12.0).color(RED)).wrap(),
                    );
                }
                if let Some(note) = s.note {
                    ui.add(
                        egui::Label::new(egui::RichText::new(note).size(12.0).color(AMBER)).wrap(),
                    );
                }
                if s.hidden > 0 {
                    label(
                        ui,
                        "Uma cópia antiga do FasterMP em outra pasta é ignorada por este programa.",
                        12.0,
                        DIM,
                    );
                }
            }
            Some(Err(e)) => {
                ui.add(
                    egui::Label::new(egui::RichText::new(e.clone()).size(12.5).color(RED)).wrap(),
                );
                if e.contains("game executable")
                    && small_button(ui, "Escolher o jogo").clicked()
                    && let Some(g) = pick_file("Escolha o game_scarlett_master.exe")
                {
                    self.profile.game = Some(g);
                    self.refresh();
                }
            }
            None => {}
        }

        // The buttons sit at the bottom of the card, the log above them.
        let rest = ui.available_rect_before_wrap();
        let buttons_y = rest.bottom() - 58.0;
        let log_rect = Rect::from_min_max(
            pos2(rest.left(), (buttons_y - 92.0).max(rest.top() + 4.0)),
            pos2(rest.right(), buttons_y - 12.0),
        );
        let p = ui.painter();
        p.rect_filled(log_rect, 2.0, Color32::from_rgba_unmultiplied(0, 0, 0, 105));
        p.rect_stroke(log_rect, 2.0, Stroke::new(1.0, linha()), StrokeKind::Inside);
        let mut y = log_rect.bottom() - 6.0;
        let status = self.status.clone();
        if let Some((ok, text)) = &status {
            let color = if *ok { GREEN } else { RED };
            for line in wrap(text, 84).into_iter().rev() {
                y -= 15.0;
                if y < log_rect.top() + 2.0 {
                    break;
                }
                p.text(
                    pos2(log_rect.left() + 8.0, y),
                    Align2::LEFT_TOP,
                    line,
                    FontId::proportional(13.0),
                    color,
                );
            }
        }
        for line in self.lines.iter().rev() {
            y -= 14.0;
            if y < log_rect.top() + 2.0 {
                break;
            }
            p.text(
                pos2(log_rect.left() + 8.0, y),
                Align2::LEFT_TOP,
                cut_end(line, 82),
                FontId::monospace(11.0),
                Color32::from_rgb(0xcf, 0xc8, 0xbd),
            );
        }
        if let Some(busy) = self.busy {
            let what = match busy {
                Act::Play => "Preparando FasterMP e Leonida RP e abrindo o jogo",
                Act::Install => "Instalando FasterMP e Leonida RP",
                Act::OpenMods => "Abrindo a pasta de mods",
            };
            let dots = ".".repeat(1 + (t * 3.0) as usize % 3);
            p.text(
                pos2(log_rect.left() + 8.0, log_rect.top() + 6.0),
                Align2::LEFT_TOP,
                format!("{what}{dots}"),
                FontId::proportional(13.0),
                AMBER,
            );
        }

        let ready = matches!(&self.shown, Some(Ok(_))) && self.busy.is_none();
        let can_start = ready
            && self
                .chosen
                .and_then(|i| self.rows[i].family.as_ref().ok().copied())
                .is_some_and(|f| f.start_verb().is_some());
        let play = Rect::from_min_size(
            pos2(rest.left(), buttons_y),
            vec2(rest.width() * 0.44, 50.0),
        );
        let install = Rect::from_min_size(
            pos2(play.right() + 12.0, buttons_y + 4.0),
            vec2(rest.width() * 0.29, 42.0),
        );
        let mods = Rect::from_min_max(
            pos2(install.right() + 12.0, buttons_y + 4.0),
            pos2(rest.right(), buttons_y + 46.0),
        );
        if botao(ui, play, "JOGAR", Botao::Cheio, can_start).clicked() {
            self.start(Act::Play);
        }
        if botao(ui, install, "SÓ INSTALAR", Botao::Vazado, ready).clicked() {
            self.start(Act::Install);
        }
        if botao(ui, mods, "PASTA DE MODS", Botao::Discreto, ready).clicked() {
            self.start(Act::OpenMods);
        }
    }
}

// ---- widgets ----

fn label(ui: &mut Ui, text: &str, size: f32, color: Color32) -> Response {
    ui.label(egui::RichText::new(text).size(size).color(color))
}

fn label_forte(ui: &mut Ui, text: &str, size: f32, color: Color32) -> Response {
    ui.label(egui::RichText::new(text).font(forte(size)).color(color))
}

fn small_button(ui: &mut Ui, text: &str) -> Response {
    ui.add(
        egui::Button::new(egui::RichText::new(text).size(12.0).color(CREAM))
            .fill(Color32::from_white_alpha(10))
            .stroke(Stroke::new(1.0, Color32::from_white_alpha(72)))
            .corner_radius(2.0),
    )
}

fn chip(f: &Result<Family, String>) -> (&'static str, Color32) {
    match f {
        Ok(Family::NoLoader) => ("NÃO CARREGA MODS", RED),
        Ok(Family::ReVictory | Family::LarpApi) => ("JOGUE POR AQUI", AMBER),
        Ok(Family::Jaxe | Family::Other) => ("SÓ INSTALAR", AMBER),
        Ok(_) => ("PRONTO", GREEN),
        Err(_) => ("DESCONHECIDO", DIM),
    }
}

/// De onde o programa veio, como `runners` e `discover` dizem (em inglês), em português.
fn de_onde(from: &str) -> &str {
    match from {
        "the VODKA launcher" => "do launcher do VODKA",
        "picked by you" => "escolhido por você",
        "your last choice" => "sua última escolha",
        "beside this launcher" => "ao lado deste launcher",
        "next to this launcher's folder" => "perto da pasta deste launcher",
        outro => outro,
    }
}

fn runner_row(ui: &mut Ui, w: f32, row: &Row, selected: bool) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 50.0), Sense::click());
    let p = ui.painter();
    let fill = if selected {
        ACCENT.gamma_multiply(0.11)
    } else if resp.hovered() {
        Color32::from_white_alpha(14)
    } else {
        Color32::from_white_alpha(6)
    };
    p.rect_filled(rect, 2.0, fill);
    if selected {
        p.rect_stroke(rect, 2.0, Stroke::new(1.0, ACCENT), StrokeKind::Inside);
        // A marca de escolhido: uma faixa na borda esquerda.
        p.rect_filled(Rect::from_min_size(rect.min, vec2(3.0, rect.height())), 0.0, ACCENT);
    }
    let name = row.family.as_ref().map_or("Programa desconhecido", |f| f.name());
    let x = rect.left() + 14.0;
    p.text(pos2(x, rect.top() + 7.0), Align2::LEFT_TOP, name, forte(15.5), CREAM);
    let sub = format!(
        "{}   ·   {}",
        short_str(&row.found.exe.to_string_lossy(), 58),
        de_onde(&row.found.from)
    );
    p.text(
        pos2(x, rect.top() + 29.0),
        Align2::LEFT_TOP,
        sub,
        FontId::proportional(11.5),
        DIM,
    );
    let (text, color) = chip(&row.family);
    let galley = p.layout_no_wrap(spaced(text), forte(10.0), color);
    let chip = Rect::from_min_size(
        pos2(rect.right() - galley.size().x - 26.0, rect.top() + 9.0),
        galley.size() + vec2(14.0, 8.0),
    );
    p.rect_filled(chip, 2.0, color.gamma_multiply(0.12));
    p.rect_stroke(chip, 2.0, Stroke::new(1.0, color.gamma_multiply(0.8)), StrokeKind::Inside);
    p.galley(chip.min + vec2(7.0, 4.0), galley, color);
    ui.add_space(4.0);
    resp
}

/// Os três botões do site: o cheio (pêssego), o vazado (borda clara) e um vazado discreto.
#[derive(Clone, Copy, PartialEq)]
enum Botao {
    Cheio,
    Vazado,
    Discreto,
}

fn botao(ui: &mut Ui, rect: Rect, text: &str, tipo: Botao, enabled: bool) -> Response {
    let resp = ui.interact(
        rect,
        egui::Id::unique(("leonida-botao", text)),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    let p = ui.painter();
    let hot = enabled && resp.hovered();
    // Sobe dois pontos ao passar o mouse, como no site.
    let rect = if hot { rect.translate(vec2(0.0, -2.0)) } else { rect };
    match tipo {
        Botao::Cheio => {
            let fundo = if hot { ACCENT_HOT } else { ACCENT };
            let (fundo, tinta) = if enabled { (fundo, INK) } else { (fundo.gamma_multiply(0.28), INK.gamma_multiply(0.85)) };
            p.rect_filled(rect, 2.0, fundo);
            p.text(
                rect.center() + vec2(0.0, 1.0),
                Align2::CENTER_CENTER,
                spaced(text),
                anton(27.0),
                tinta,
            );
        }
        Botao::Vazado | Botao::Discreto => {
            let claro = tipo == Botao::Vazado;
            let (borda, tinta) = match (enabled, claro) {
                (true, true) => (Color32::from_white_alpha(if hot { 160 } else { 97 }), CREAM),
                (true, false) => (Color32::from_white_alpha(if hot { 110 } else { 48 }), DIM),
                (false, _) => (Color32::from_white_alpha(26), DIM.gamma_multiply(0.45)),
            };
            p.rect_filled(
                rect,
                2.0,
                if hot { Color32::from_white_alpha(22) } else { Color32::from_rgba_unmultiplied(15, 15, 23, 110) },
            );
            p.rect_stroke(rect, 2.0, Stroke::new(1.0, borda), StrokeKind::Inside);
            p.text(rect.center(), Align2::CENTER_CENTER, spaced(text), forte(12.0), tinta);
        }
    }
    resp
}

// ---- drawing ----

fn vgrad(p: &Painter, r: Rect, top: Color32, bottom: Color32) {
    let mut m = Mesh::default();
    m.colored_vertex(r.left_top(), top);
    m.colored_vertex(r.right_top(), top);
    m.colored_vertex(r.right_bottom(), bottom);
    m.colored_vertex(r.left_bottom(), bottom);
    m.add_triangle(0, 1, 2);
    m.add_triangle(0, 2, 3);
    p.add(Shape::mesh(m));
}

/// Uma faixa com degradê na horizontal: `stops` são (posição de 0 a 1, cor).
fn hgrad(p: &Painter, r: Rect, stops: &[(f32, Color32)]) {
    let mut m = Mesh::default();
    for (f, c) in stops {
        let x = r.left() + r.width() * f;
        m.colored_vertex(pos2(x, r.top()), *c);
        m.colored_vertex(pos2(x, r.bottom()), *c);
    }
    for i in 0..stops.len().saturating_sub(1) as u32 {
        let a = i * 2;
        m.add_triangle(a, a + 1, a + 2);
        m.add_triangle(a + 1, a + 3, a + 2);
    }
    p.add(Shape::mesh(m));
}

/// O fundo: a arte da capa do site cobrindo a janela, escurecida do lado do cartão.
fn backdrop(p: &Painter, r: Rect, arte: Option<&Arte>) {
    p.rect_filled(r, 0.0, BG);
    if let Some(a) = arte {
        let [iw, ih] = a.capa.resolution();
        let (iw, ih) = (iw as f32, ih as f32);
        let s = (r.width() / iw).max(r.height() / ih);
        let (uw, uh) = (r.width() / (iw * s), r.height() / (ih * s));
        // Presa à esquerda e ao alto: o que sobra da arte fica à direita do cartão.
        p.image(
            a.capa.id(),
            r,
            Rect::from_min_size(pos2(0.0, (1.0 - uh) * 0.2), vec2(uw, uh)),
            Color32::WHITE,
        );
    }
    let sombra = |a: f32| Color32::from_rgba_unmultiplied(12, 11, 18, (a * 255.0) as u8);
    hgrad(
        p,
        r,
        &[
            (0.0, sombra(0.97)),
            (0.44, sombra(0.93)),
            (0.62, sombra(0.60)),
            (0.80, sombra(0.10)),
            (1.0, sombra(0.04)),
        ],
    );
    let base = Rect::from_min_max(pos2(r.left(), r.bottom() - r.height() * 0.30), r.max);
    vgrad(p, base, Color32::TRANSPARENT, Color32::from_rgba_unmultiplied(16, 17, 23, 240));
    let alto = Rect::from_min_max(r.min, pos2(r.right(), r.top() + 110.0));
    vgrad(p, alto, Color32::from_rgba_unmultiplied(7, 8, 12, 150), Color32::TRANSPARENT);
}

/// O alto da janela: o logo, o selo do teste público e, no pé à direita, a nota da arte.
fn title(p: &Painter, r: Rect, arte: Option<&Arte>) {
    let at = pos2(r.left() + 24.0, r.top() + 8.0);
    let x = match arte {
        Some(a) => {
            let logo = Rect::from_min_size(at, vec2(208.0, 104.0));
            p.image(
                a.logo.id(),
                logo,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
            logo.right() + 20.0
        }
        None => {
            p.text(at + vec2(6.0, 22.0), Align2::LEFT_TOP, "LEONIDA RP", anton(52.0), CREAM);
            at.x + 268.0
        }
    };
    let cor = Color32::from_rgb(0xf8, 0xd1, 0xa9);
    let galley = p.layout_no_wrap(spaced("TESTE PÚBLICO ABERTO"), forte(10.0), cor);
    let selo = Rect::from_min_size(pos2(x, r.top() + 36.0), galley.size() + vec2(36.0, 14.0));
    p.rect_filled(selo, 0.0, Color32::from_rgba_unmultiplied(24, 22, 28, 175));
    p.rect_stroke(selo, 0.0, Stroke::new(1.0, Color32::from_white_alpha(37)), StrokeKind::Inside);
    let bola = pos2(selo.left() + 13.0, selo.center().y);
    p.circle_filled(bola, 6.5, Color32::from_rgba_unmultiplied(255, 155, 91, 50));
    p.circle_filled(bola, 3.5, Color32::from_rgb(0xff, 0xba, 0x76));
    p.galley(pos2(selo.left() + 25.0, selo.top() + 7.0), galley, cor);
    p.text(
        pos2(x + 1.0, selo.bottom() + 10.0),
        Align2::LEFT_TOP,
        spaced("GTA VI  ·  ROLEPLAY BRASIL"),
        forte(10.0),
        DIM,
    );
    p.text(
        pos2(r.right() - 22.0, r.bottom() - 14.0),
        Align2::RIGHT_BOTTOM,
        spaced(&format!("ARTE CONCEITUAL  ·  LAUNCHER {}", env!("CARGO_PKG_VERSION"))),
        forte(9.0),
        DIM.gamma_multiply(0.8),
    );
}

// ---- text ----

/// As linhas e os erros do FasterMP (em inglês em `main.rs`, que segue o oficial) em português,
/// para a janela. Só troca trechos conhecidos; o resto passa como veio.
fn traduz(s: &str) -> String {
    const TROCAS: &[(&str, &str)] = &[
        ("Checking the signed FasterMP release...", "Conferindo a versão assinada do FasterMP..."),
        (" is up to date.", " está em dia."),
        (" verified and ready.", " conferido e pronto."),
        ("FasterMP host verified; it waits beside the old one and goes in with FasterMP at the next PLAY or INSTALL with the game closed.", "Host do FasterMP conferido; ele entra junto com o FasterMP no próximo JOGAR ou SÓ INSTALAR com o jogo fechado."),
        ("FasterMP host verified: ", "Host do FasterMP conferido: "),
        ("Could not start the VODKA launcher: ", "Não deu para abrir o launcher do VODKA: "),
        ("Could not start the runner: ", "Não deu para abrir o jogo: "),
        ("Started through the VODKA launcher (Quick Play), with your VODKA settings. Startup errors: ", "Aberto pelo launcher do VODKA (Quick Play), com as suas configurações. Erros de início em: "),
        ("Runner started with the bundled FasterMP host. Startup errors: ", "Jogo aberto com o FasterMP. Erros de início em: "),
        (" is still running: close the game, then press PLAY. INSTALL works with it open, but the new build only goes in at the next PLAY or INSTALL with the game closed.", " ainda está aberto: feche o jogo e aperte JOGAR. O SÓ INSTALAR funciona com ele aberto, mas a versão nova só entra no próximo JOGAR ou SÓ INSTALAR com o jogo fechado."),
        (" is running: nothing changes in the running game. Press PLAY or INSTALL here after closing it to finish.", " está aberto: nada muda no jogo aberto. Depois de fechar, aperte JOGAR ou SÓ INSTALAR aqui para terminar."),
        ("FasterMP is installed in this runner's mods folder.", "FasterMP instalado na pasta de mods deste programa."),
        ("FasterMP is installed. You can start the game from your usual launcher too; press F8 in game for FasterMP.", "FasterMP instalado. Você também pode abrir o jogo pelo seu launcher de sempre; no jogo, F8 abre o FasterMP."),
        ("FasterMP: installed where this runner loads it.", "FasterMP: instalado onde este programa carrega."),
        ("FasterMP: not installed yet.", "FasterMP: ainda não instalado."),
        ("Update unavailable (", "Sem atualização agora ("),
        ("); keeping verified FasterMP build ", "); fica o FasterMP já conferido, build "),
        ("the runner's own", "a do próprio programa"),
        ("Runner: ", "Programa: "),
        ("Game: ", "Jogo: "),
        ("Save data: ", "Saves: "),
        ("Shader cache: ", "Cache de shaders: "),
    ];
    let mut s = s.to_owned();
    for (de, para) in TROCAS {
        if s.contains(de) {
            s = s.replace(de, para);
        }
    }
    s
}

fn spaced(s: &str) -> String {
    s.chars()
        .map(|c| c.to_string())
        .collect::<Vec<_>>()
        .join("\u{200A}")
}

fn short_str(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max {
        return s.to_owned();
    }
    let tail: String = s.chars().skip(n - (max - 1)).collect();
    format!("…{tail}")
}

/// A log line, cut at its end to fit.
fn cut_end(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_owned();
    }
    let head: String = s.chars().take(max - 1).collect();
    format!("{head}…")
}

fn short(p: &Path, max: usize) -> String {
    short_str(&p.to_string_lossy(), max)
}

fn wrap(s: &str, width: usize) -> Vec<String> {
    let mut out = vec![String::new()];
    for word in s.split_whitespace() {
        let last = out.last_mut().expect("one line");
        if !last.is_empty() && last.chars().count() + 1 + word.chars().count() > width {
            out.push(word.to_owned());
        } else {
            if !last.is_empty() {
                last.push(' ');
            }
            last.push_str(word);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_helpers_keep_the_end_of_paths_and_wrap_words() {
        assert_eq!(short_str("C:\\a\\b\\larp.exe", 100), "C:\\a\\b\\larp.exe");
        let cut = short_str("C:\\very\\long\\folder\\bin\\larp.exe", 12);
        assert!(cut.starts_with('…') && cut.ends_with("\\larp.exe"));
        assert_eq!(cut.chars().count(), 12);
        assert_eq!(wrap("one two three", 7), vec!["one two", "three"]);
        assert_eq!(cut_end("abcdef", 4), "abc…");
        // LEONIDA 20/12: as linhas do FasterMP saem em português na janela.
        assert_eq!(traduz("FasterMP build 196 is up to date."), "FasterMP build 196 está em dia.");
        assert_eq!(traduz("uma linha nossa"), "uma linha nossa");
        assert_eq!(de_onde("the VODKA launcher"), "do launcher do VODKA");
        assert!(pixels(CAPA).is_some() && pixels(LOGO).is_some() && pixels(ICONE).is_some());
    }
}
