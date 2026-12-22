//! LEONIDA 20/12/2026 (launcher 0.2.5): o que a janela confere em segundo plano enquanto fica
//! aberta: se o jogo está aberto, se o servidor está no ar e com quantos jogando, se saiu versão
//! nova do programa do Leonida RP ou do launcher, e as novidades do release. Achando versão nova
//! depois do começo, apita e pisca na barra de tarefas.
//!
//! Nada aqui troca arquivo: só olha e avisa. Quem instala é o JOGAR (`leonida::instalar`) e a
//! troca do launcher (`auto::trocar_se_pronto`).

use eframe::egui;
use serde::Deserialize;
use std::{
    path::PathBuf,
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// O título da janela: é por ele (e pela classe) que um segundo launcher acha o primeiro.
pub const TITULO: &str = "Launcher Leonida RP";
/// A classe das janelas do winit, a biblioteca de janela do eframe.
const CLASSE: &str = "Window Class";
/// A chave pública do servidor do Leonida RP na lista do FasterMP (pública: a lista mostra).
pub(crate) const CHAVE_DO_SERVIDOR: &str = "0d66ba80c9f6dd77cfb7fe5e5c384f9ab21bf4fd74a500bffa60a0e0053ec6ae";
/// Reserva, se a chave do servidor mudar um dia: o nome na lista.
const NOME_DO_SERVIDOR: &str = "leonida rp brasil";
/// Sem sinal do servidor por mais que isto, a lista ainda o mostra, mas ele não está no ar.
const SINAL_VELHO: u64 = 180;
const MAIOR_NOVIDADES: u64 = 16 * 1024;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Servidor {
    NoAr { jogando: usize, vagas: u32 },
    Fora,
    /// A lista não respondeu: nada a dizer.
    SemLista,
}

#[derive(Clone, Deserialize, PartialEq, Debug)]
pub struct Novidade {
    #[serde(default)]
    pub data: String,
    pub texto: String,
}

#[derive(Deserialize)]
struct Novidades {
    itens: Vec<Novidade>,
}

#[derive(Clone, Default)]
pub struct Estado {
    pub servidor: Option<Servidor>,
    pub jogo_aberto: bool,
    /// A versão do programa do Leonida RP que saiu e ainda não está instalada.
    pub leonida_nova: Option<String>,
    pub novidades: Vec<Novidade>,
}

static ESTADO: LazyLock<Mutex<Estado>> =
    LazyLock::new(|| Mutex::new(Estado { novidades: novidades_de_casa(), ..Default::default() }));
/// Onde o programa do Leonida RP fica instalado (a janela diz, quando sabe o jogo escolhido).
static MODS: Mutex<Option<PathBuf>> = Mutex::new(None);
/// A janela pede uma conferência já (acabou de instalar, trocou de jogo).
static AGORA: AtomicBool = AtomicBool::new(false);

fn com<T>(f: impl FnOnce(&mut Estado) -> T) -> T {
    f(&mut ESTADO.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
}

pub fn estado() -> Estado {
    com(|e| e.clone())
}

pub fn pasta_de_mods(pasta: Option<PathBuf>) {
    let mut m = MODS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if *m != pasta {
        *m = pasta;
        AGORA.store(true, Ordering::Relaxed);
    }
}

/// O JOGAR ou o INSTALAR terminou bem: o que havia de novo entrou.
pub fn instalou() {
    com(|e| e.leonida_nova = None);
    AGORA.store(true, Ordering::Relaxed);
}

fn limpa(s: &str, max: usize) -> String {
    s.chars().filter(|c| !c.is_control()).take(max).collect::<String>().trim().to_owned()
}

/// As novidades de um `novidades.json`: no máximo 5, texto curto, sem caracteres de controle.
pub fn ler_novidades(bytes: &[u8]) -> Vec<Novidade> {
    serde_json::from_slice::<Novidades>(bytes)
        .map(|n| n.itens)
        .unwrap_or_default()
        .into_iter()
        .map(|n| Novidade { data: limpa(&n.data, 10), texto: limpa(&n.texto, 150) })
        .filter(|n| !n.texto.is_empty())
        .take(5)
        .collect()
}

/// As que vieram dentro deste launcher: valem até o release responder.
pub fn novidades_de_casa() -> Vec<Novidade> {
    ler_novidades(include_bytes!("../novidades.json"))
}

/// As do último release, assinadas com a nossa chave (como o `leonida.json`).
fn novidades_do_release() -> Result<Vec<Novidade>, String> {
    let agente: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).build().into();
    let json = crate::leonida::baixar(&agente, "novidades.json", MAIOR_NOVIDADES)?;
    let sig = String::from_utf8(crate::leonida::baixar(&agente, "novidades.json.sig", 4096)?).map_err(|_| "assinatura ilegível".to_owned())?;
    if !larp_net::identity::verify(crate::leonida::CHAVE.trim(), &json, sig.trim()) {
        return Err("a assinatura das novidades não é a do Leonida RP".into());
    }
    let lista = ler_novidades(&json);
    if lista.is_empty() { Err("sem novidades".into()) } else { Ok(lista) }
}

fn servidor() -> Servidor {
    let Ok(lista) = larp_net::list::fetch(larp_net::list::DEFAULT_LIST) else {
        return Servidor::SemLista;
    };
    let agora = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_secs());
    let nosso = lista
        .iter()
        .find(|s| s.key.eq_ignore_ascii_case(CHAVE_DO_SERVIDOR))
        .or_else(|| lista.iter().find(|s| s.listing.name.to_lowercase().contains(NOME_DO_SERVIDOR)));
    match nosso {
        Some(s) if agora.saturating_sub(s.seen) <= SINAL_VELHO => {
            Servidor::NoAr { jogando: s.listing.occupancy(), vagas: s.listing.max_players }
        }
        _ => Servidor::Fora,
    }
}

/// Começa as conferências. `ctx`: para a janela se redesenhar quando algo muda.
pub fn comecar(ctx: egui::Context) {
    std::thread::spawn(move || {
        let inicio = Instant::now();
        let mut prox_servidor = Instant::now();
        let mut prox_versao = Instant::now() + Duration::from_secs(3);
        let mut voltas = 0u32;
        let mut tem_novidades = false;
        let mut avisado_leonida: Option<String> = None;
        let mut avisado_launcher: Option<String> = None;
        loop {
            let mut mudou = false;
            let aberto = crate::game_running().ok().flatten().is_some();
            mudou |= com(|e| std::mem::replace(&mut e.jogo_aberto, aberto) != aberto);
            if Instant::now() >= prox_servidor {
                prox_servidor = Instant::now() + Duration::from_secs(60);
                let s = servidor();
                mudou |= com(|e| e.servidor.replace(s) != Some(s));
            }
            if Instant::now() >= prox_versao || AGORA.swap(false, Ordering::Relaxed) {
                prox_versao = Instant::now() + Duration::from_secs(300);
                voltas += 1;
                if !tem_novidades && let Ok(lista) = novidades_do_release() {
                    tem_novidades = true;
                    mudou |= com(|e| std::mem::replace(&mut e.novidades, lista.clone()) != lista);
                }
                // Na primeira volta quem confere o launcher é o `auto::comecar`.
                if voltas > 1 {
                    crate::auto::conferir_de_novo();
                }
                let mods = MODS.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                // Sem resposta do release fica o que já se sabia.
                if let Some(Ok(nova)) = mods.map(|m| crate::leonida::mais_nova(&m)) {
                    mudou |= com(|e| std::mem::replace(&mut e.leonida_nova, nova.clone()) != nova);
                }
                // No começo a pessoa está olhando a janela: o apito é para o que sai depois.
                let cedo = inicio.elapsed() < Duration::from_secs(45);
                let nova = com(|e| e.leonida_nova.clone());
                let launcher = crate::auto::esperando();
                let mut apita = false;
                if nova.is_some() && nova != avisado_leonida {
                    apita = true;
                }
                if launcher.is_some() && launcher != avisado_launcher {
                    apita = true;
                    mudou = true;
                }
                avisado_leonida = nova;
                avisado_launcher = launcher;
                if apita && !cedo {
                    apitar();
                }
            }
            if mudou {
                ctx.request_repaint();
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
}

fn largo(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// A janela deste launcher (a deste processo: outro launcher aberto tem o mesmo título).
fn janela() -> windows_sys::Win32::Foundation::HWND {
    use windows_sys::Win32::{
        System::Threading::GetCurrentProcessId,
        UI::WindowsAndMessaging::{FindWindowExW, GetWindowThreadProcessId},
    };
    let (classe, titulo) = (largo(CLASSE), largo(TITULO));
    let mut hwnd = std::ptr::null_mut();
    // SAFETY: os dois textos terminam em zero e vivem até o fim; `hwnd` vem da própria busca.
    unsafe {
        let eu = GetCurrentProcessId();
        loop {
            hwnd = FindWindowExW(std::ptr::null_mut(), hwnd, classe.as_ptr(), titulo.as_ptr());
            if hwnd.is_null() {
                return hwnd;
            }
            let mut dono = 0;
            GetWindowThreadProcessId(hwnd, &mut dono);
            if dono == eu {
                return hwnd;
            }
        }
    }
}

/// O som de aviso do Windows e a barra de tarefas piscando até a janela vir para a frente.
pub fn apitar() {
    use windows_sys::Win32::{
        System::Diagnostics::Debug::MessageBeep,
        UI::WindowsAndMessaging::{FLASHW_TIMERNOFG, FLASHW_TRAY, FLASHWINFO, FlashWindowEx, MB_ICONASTERISK},
    };
    // SAFETY: `FLASHWINFO` inteiro preenchido; `hwnd` é a nossa janela, conferida.
    unsafe {
        MessageBeep(MB_ICONASTERISK);
        let hwnd = janela();
        if !hwnd.is_null() {
            let pisca = FLASHWINFO {
                cbSize: size_of::<FLASHWINFO>() as u32,
                hwnd,
                dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
                uCount: 0,
                dwTimeout: 0,
            };
            FlashWindowEx(&pisca);
        }
    }
}

/// Traz a nossa janela para a frente (outro launcher foi aberto e chamou).
fn mostrar() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow};
    let hwnd = janela();
    if hwnd.is_null() {
        return;
    }
    // SAFETY: `hwnd` é a nossa janela, conferida.
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd);
    }
}

/// Um launcher só por vez. False: já há um aberto, que foi chamado para a frente; este sai.
///
/// A marca é um mutex com nome; o chamado, um evento com nome que o primeiro launcher fica
/// ouvindo. Assim o segundo não precisa achar a janela do primeiro.
pub fn unico() -> bool {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError},
        System::Threading::{CreateEventW, CreateMutexW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent, WaitForSingleObject},
        UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow},
    };
    let (marca, chamado) = (largo("Local\\LeonidaRP.Launcher"), largo("Local\\LeonidaRP.Launcher.Mostrar"));
    // SAFETY: os nomes terminam em zero. O mutex e o evento ficam abertos até o processo sair,
    // de propósito: são eles que dizem "há um launcher aberto".
    unsafe {
        let m = CreateMutexW(std::ptr::null(), 0, marca.as_ptr());
        let ja_havia = !m.is_null() && GetLastError() == ERROR_ALREADY_EXISTS;
        // Aberto pelo launcher antigo na troca: o antigo está fechando, este fica.
        if ja_havia && std::env::var_os("LEONIDA_LAUNCHER_ATUALIZADO").is_none() {
            let e = OpenEventW(EVENT_MODIFY_STATE, 0, chamado.as_ptr());
            if !e.is_null() {
                // O primeiro só pode vir para a frente se quem está na frente (este) deixar.
                AllowSetForegroundWindow(ASFW_ANY);
                SetEvent(e);
                CloseHandle(e);
                return false;
            }
        }
        let e = CreateEventW(std::ptr::null(), 0, 0, chamado.as_ptr());
        if !e.is_null() {
            let e = e as usize;
            std::thread::spawn(move || {
                // O evento não é fechado enquanto o processo vive.
                while WaitForSingleObject(e as _, INFINITE) == 0 {
                    mostrar();
                }
            });
        }
        true
    }
}

/// Abre um endereço nosso (o Discord, o site) no navegador da pessoa.
pub fn abrir(endereco: &str) {
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    // SAFETY: textos terminados em zero, vivos até a chamada voltar.
    unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            largo("open").as_ptr(),
            largo(endereco).as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn novidades_curtas_limpas_e_no_maximo_cinco() {
        let casa = novidades_de_casa();
        assert!(!casa.is_empty() && casa.len() <= 5);
        let muitas = format!(
            r#"{{"itens":[{}]}}"#,
            (0..9).map(|i| format!(r#"{{"data":"0{i}/01","texto":"item {i}"}}"#)).collect::<Vec<_>>().join(",")
        );
        assert_eq!(ler_novidades(muitas.as_bytes()).len(), 5);
        let sujo = ler_novidades("{\"itens\":[{\"texto\":\"a\\nb\\u0007c\"},{\"data\":\"x\",\"texto\":\"  \"}]}".as_bytes());
        assert_eq!(sujo, vec![Novidade { data: String::new(), texto: "abc".into() }]);
        let longo = ler_novidades(format!(r#"{{"itens":[{{"texto":"{}"}}]}}"#, "x".repeat(400)).as_bytes());
        assert_eq!(longo[0].texto.chars().count(), 150);
        assert!(ler_novidades(b"nao e json").is_empty());
    }
}
