//! Teste do dinheiro do jogo (plano 004, "espelho do dinheiro").
//!
//! F7 abre um painel que mostra a carteira, o banco e o cofre do jogo; as
//! teclas 1 a 4 somam um valor à carteira ou ao banco pelas mesmas funções que
//! o jogo usa para dar dinheiro. Depois de aberto uma vez, o mod avisa cada
//! mudança de saldo (uma compra, por exemplo) e a anota em `dinheiro.log`, na
//! pasta de dados do mod.
//!
//! O painel usa números e não setas: a seta para cima abre o celular do jogo
//! mesmo com o painel aberto (visto no teste de 19/12).
//!
//! Só vale para o build 1794606036 do jogo (1.0.2.1). Em outro build, ou se
//! alguma função não começar com os bytes conferidos, o mod não chama nada.
//!
//! O que foi conferido no executável em 19/12:
//! - o dinheiro é o item `currency_cash` do inventário do personagem; carteira,
//!   banco e cofre são compartimentos desse inventário;
//! - o jogo lê cada saldo por uma função sem argumentos (as três abaixo);
//! - para dar dinheiro, o jogo pega o inventário do personagem, o campo +198h
//!   dele (quem recebe as transações) e chama a função de somar com o item, o
//!   valor, o motivo e um sinal; a resposta é o número da transação;
//! - essa função abre uma transação, pergunta ao jogo onde o valor cabe (no
//!   compartimento padrão do item, a carteira), monta um pedido por lugar e
//!   fecha a transação. Para o banco fazemos os mesmos passos, só que
//!   perguntando pelo compartimento do banco.

use std::io::Write;
use std::sync::atomic::{AtomicUsize, Ordering};

use larp_mod_api::panel::{Panel, Surface};
use larp_mod_api::{Mod, Tone, game, larp_mod, vk};

larp_mod!("leonida-dinheiro", main);

mod vestir;
mod assinar;
mod envio;
mod blips;
mod armas; // LEONIDA 19/12: teste de armas (plano 011)
mod pedestres; // LEONIDA 19/12: rua sem pedestres do jogo
use vestir::Peca;

/// O que foi comprado em loja de roupa ou barbeiro e o jogo não deixou no
/// corpo: guardado aqui e vestido de novo pela DLL.
struct Guarda {
    pecas: Vec<Peca>,
    /// Tentativas de vestir cada peça desde o último corpo novo.
    tentativas: Vec<(u32, u8)>,
}

impl Guarda {
    fn arquivo(m: &Mod) -> std::path::PathBuf {
        m.data_dir().join("roupas.txt")
    }

    fn abrir(m: &Mod) -> Guarda {
        let texto = std::fs::read_to_string(Self::arquivo(m)).unwrap_or_default();
        let hex = |t: &str| u32::from_str_radix(t, 16).ok();
        let pecas = texto
            .lines()
            .filter_map(|l| {
                let mut p = l.split_whitespace();
                let item = hex(p.next()?)?;
                let cor = p.next().and_then(|c| if c == "-" { None } else { hex(c) });
                let categoria = hex(p.next()?)?;
                Some(Peca { item, cor, categoria })
            })
            .collect();
        Guarda { pecas, tentativas: Vec::new() }
    }

    fn gravar(&self, m: &Mod) {
        let texto: String = self
            .pecas
            .iter()
            .map(|p| format!("{:08x} {} {:08x}\n", p.item, p.cor.map_or("-".to_owned(), |c| format!("{c:08x}")), p.categoria))
            .collect();
        let _ = std::fs::create_dir_all(m.data_dir());
        let _ = std::fs::write(Self::arquivo(m), texto);
    }

    /// Guarda as peças novas: uma por categoria, a mais nova fica.
    fn somar(&mut self, novas: &[Peca]) {
        for n in novas {
            self.pecas.retain(|p| p.categoria != n.categoria && p.item != n.item);
            self.pecas.push(*n);
        }
    }
}

fn lista(pecas: &[Peca]) -> String {
    pecas
        .iter()
        .map(|p| format!("{:08x}/{}/{:08x}", p.item, p.cor.map_or("-".to_owned(), |c| format!("{c:08x}")), p.categoria))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Este build do jogo: `SizeOfImage` e `TimeDateStamp` do cabeçalho.
const TAMANHO: u32 = 0x0B06_D000;
const CARIMBO: u32 = 0x6AF7_83D4;
/// Onde o jogo costuma ficar na memória (a base que o executável pede).
const BASE_PEDIDA: usize = 0x1_4000_0000;

/// Ponteiro para os dados do jogador local; nele, +9Ch é o personagem.
const JOGADOR: usize = 0x0AB5_6E38;
const JOGADOR_PERSONAGEM: usize = 0x9C;
/// O número que o jogo devolve quando nenhuma transação foi feita.
const SEM_TRANSACAO: usize = 0x0AB3_CD80;
/// `fn(personagem: u32) -> inventário` (nulo se não houver).
const INVENTARIO_DE: usize = 0x050A_B0D0;
/// No inventário: quem recebe as transações dele.
const TRANSACOES_EM: usize = 0x198;
/// `fn(transações, &mut feito, item, valor, motivo, &sinal)`.
const SOMAR: usize = 0x011F_C930;
/// `fn() -> i64`: quanto o jogador local tem em cada lugar.
const LER_CARTEIRA: usize = 0x00B7_C9E0;
const LER_BANCO: usize = 0x00B7_C910;
const LER_COFRE: usize = 0x00B7_C990;

/// Os passos de dentro da função de somar (os nomes são nossos):
/// `fn(transações, motivo, sinal, 0) -> transação`.
const ABRIR: usize = 0x02EC_2410;
/// `fn(transações, item, valor, &mut Lugares, compartimento, 0) -> bool`;
/// compartimento nulo: o padrão do item.
const LUGARES: usize = 0x008F_8C70;
/// `fn(pedido, item, valor, lugar, vaga, 0, motivo, &guid, 0, 1)`.
const PEDIDO: usize = 0x02EB_A520;
/// `fn(transação, pedido, sinal)`.
const JUNTAR: usize = 0x015A_4F20;
/// `fn(pedido)`.
const SOLTAR: usize = 0x00BF_E920;
/// `fn(transações, &mut feito, &mut transação)`.
const FECHAR: usize = 0x00DA_ABA0;
/// `fn(ponteiro)`: devolve memória que o jogo reservou.
const LIBERAR: usize = 0x04D9_C130;
/// `fn(nome: u32) -> compartimento` (nulo se não existir).
const COMPARTIMENTO_DE: usize = 0x0333_8D40;
/// Os 16 bytes com que o identificador de um item novo começa.
const GUID_VAZIO: usize = 0x0ABB_6900;
/// Na transação: quantos pedidos ela tem.
const PEDIDOS_EM: usize = 0x16C;

/// Tira parte de um item: `fn(transações, &mut feito, item, valor, DE_ONDE,
/// motivo, &sinal, 0)`. O jogo só a chama quando há mais do que `valor`.
const TIRAR: usize = 0x02EC_18F0;
/// O jogo publica os saldos (total, carteira, cofre, banco) para quem mostra
/// dinheiro (HUD, telas); a função que lê os quatro saldos a chama assim.
const AVISAR: usize = 0x00B7_CA60;
/// O total (carteira e banco), lido pela mesma função.
const LER_TOTAL: usize = 0x00B7_CA30;
/// De onde tirar e o sinal, como o jogo os passa; e um dos motivos que a
/// função de tirar do jogo aceita.
const DE_ONDE: u32 = 0xB011_7842;
const SINAL_DE_TIRAR: u8 = 0x22;
const MOTIVO_DE_TIRAR: u32 = 0x518E_5C1C;

/// A conta corrente (`bank_checking`) e as caixas de dinheiro dela, na ordem
/// em que a história as dá. Sem conta e caixa o banco não tem onde guardar.
/// Os nomes e os números das caixas são das anotações do Save Garage (GPL-3.0).
const CONTA_E_CAIXAS: [(u32, &str); 5] = [
    (0x33D9_3B8C, "conta"),
    (0x2645_7C8E, "caixa de $15.000"),
    (0x3389_4998, "caixa de $85.000"),
    (0x00FC_0216, "caixa de $400.000"),
    (0xDB44_180C, "caixa de $1.500.000"),
];

/// Nativas de inventário das anotações (o inventário de um personagem, e
/// quantos de um item há nele): aqui só se confere se este build as tem.
/// O lugar do inventário onde ficam as contas do banco (não é roupa). Cada
/// tipo de roupa comprada entra num lugar seu (camisa 025dd593, calça 7b3af719).
const LUGAR_BANCOS: u32 = 0xC83A_E766;
const INVENTARIO_DO_PERSONAGEM: u64 = 0x5C09_919C_EC2D_CB5D;
const QUANTIDADE_DO_ITEM: u64 = 0x0368_8421_1878_0FA2;

/// A tecla 6, passo a passo.
#[derive(Clone, Copy)]
enum Passo {
    /// Pergunta ao banco se cabe dinheiro, e quanto.
    Olhar,
    /// Pede o item de `CONTA_E_CAIXAS`, só se o banco ainda não tem lugar.
    DarSeFalta(usize),
    /// Pede o item, só com o banco já aberto (as caixas maiores).
    DarSeAberto(usize),
}

/// Receita provada no jogo (19/12): a primeira conta não serve de lugar; com
/// uma segunda conta, a caixa entra e o banco ganha lugar. Cada passo de dar
/// só age se o banco ainda não tem lugar; com lugar, as caixas maiores.
const ABRIR_CONTA: [Passo; 11] = [
    Passo::Olhar,
    Passo::DarSeFalta(0),
    Passo::DarSeFalta(1),
    Passo::Olhar,
    Passo::DarSeFalta(0),
    Passo::DarSeFalta(1),
    Passo::Olhar,
    Passo::DarSeAberto(2),
    Passo::DarSeAberto(3),
    Passo::DarSeAberto(4),
    Passo::Olhar,
];

/// O item "dinheiro" (`currency_cash`) e o motivo com que o jogo o entrega.
const DINHEIRO: u32 = 0x7C40_7083;
const MOTIVO: u32 = 0xBC94_03C8;
/// O compartimento do banco (`pathset_player_currency_bank`).
const BANCO: u32 = 0x545A_A73A;

/// O bolso do jogo não passa disso.
const MAXIMO: i32 = 20_000;

/// Como cada função começa neste build. Se uma delas não bater (outro build,
/// ou alguém a alterou na memória), nada é chamado.
const COMECOS: [(usize, [u8; 12]); 16] = [
    (INVENTARIO_DE, [0x48, 0x83, 0xEC, 0x28, 0xE8, 0x17, 0x00, 0x00, 0x00, 0x48, 0x85, 0xC0]),
    (SOMAR, [0x4D, 0x85, 0xC9, 0x0F, 0x8F, 0xA7, 0x7E, 0xCC, 0x01, 0x8B, 0x05, 0x41]),
    (LER_CARTEIRA, [0x48, 0x83, 0xEC, 0x28, 0x48, 0x8B, 0x05, 0x4D, 0xA4, 0xFD, 0x09, 0x48]),
    (LER_BANCO, [0x48, 0x83, 0xEC, 0x28, 0x48, 0x8B, 0x05, 0x1D, 0xA5, 0xFD, 0x09, 0x48]),
    (LER_COFRE, [0x48, 0x83, 0xEC, 0x28, 0x48, 0x8B, 0x05, 0x9D, 0xA4, 0xFD, 0x09, 0x48]),
    (ABRIR, [0x48, 0x83, 0xEC, 0x28, 0x89, 0xD0, 0x48, 0x8D, 0x54, 0x24, 0x27, 0x44]),
    (LUGARES, [0x41, 0x57, 0x41, 0x56, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81]),
    (PEDIDO, [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x81, 0xEC, 0x48]),
    (JUNTAR, [0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x81, 0xEC, 0x18, 0x02, 0x00, 0x00]),
    (SOLTAR, [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48]),
    (FECHAR, [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xD6, 0x49, 0x8B]),
    (LIBERAR, [0xE9, 0x1B, 0x00, 0x00, 0x00, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC, 0xCC]),
    (COMPARTIMENTO_DE, [0x56, 0x48, 0x8B, 0x05, 0x58, 0xE8, 0x87, 0x07, 0x48, 0x85, 0xC0, 0x74]),
    (TIRAR, [0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53]),
    (AVISAR, [0x48, 0x83, 0xEC, 0x48, 0x48, 0x8D, 0x44, 0x24, 0x40, 0x4C, 0x8D, 0x5C]),
    (LER_TOTAL, [0x48, 0x83, 0xEC, 0x28, 0x48, 0x8B, 0x05, 0xFD, 0xA3, 0xFD, 0x09, 0x48]),
];

/// Um lugar onde o jogo diz que um valor cabe: 38h bytes, dos quais lemos o
/// dono (+0), o destino (+8), quanto cabe (+20h) e a vaga (+30h).
const LUGAR: usize = 0x38;

/// A lista de lugares que o jogo preenche: quantos cabem, quantos há, onde
/// estão, e espaço para quatro (o jogo reserva mais se precisar).
#[repr(C, align(16))]
struct Lugares {
    cabem: u32,
    quantos: u32,
    itens: *mut u8,
    aqui: [u8; LUGAR * 4],
}

/// O espaço em que o jogo monta um pedido (ele usa 1E8h).
#[repr(C, align(16))]
struct Pedido([u8; 0x400]);

/// Um identificador de item (16 bytes, alinhado como o jogo o lê).
#[repr(C, align(16))]
struct Guid([u8; 16]);

unsafe extern "system" {
    fn VirtualQuery(em: *const u8, info: *mut Regiao, tamanho: usize) -> usize;
    fn GetModuleHandleA(nome: *const u8) -> usize;
    fn GetCurrentProcess() -> usize;
    fn ReadProcessMemory(processo: usize, de: *const u8, para: *mut u8, tamanho: usize, lidos: *mut usize) -> i32;
}

// LEONIDA 20/12 (queda do jogo às 08:03 UTC): as threads que este mod cria (pedidos à ponte,
// varreduras de memória) rodam código desta DLL. O hospedeiro troca a DLL a quente quando o
// arquivo muda; com uma thread nossa ainda viva, ela voltava para um endereço onde já estava
// o código da versão nova e derrubava o jogo (despejo vodka.exe.18588: pilha só de retornos
// da 0.10.9, execução no endereço 0). O hospedeiro pergunta `larp_mod_can_unload` antes de
// descarregar e espera enquanto a resposta for não: respondemos sim só sem thread viva.
static THREADS: std::sync::Mutex<Vec<std::thread::JoinHandle<()>>> = std::sync::Mutex::new(Vec::new());

/// Tira da lista as threads que já acabaram, esperando o fim de verdade de cada uma (o
/// `join` só volta com a thread encerrada no sistema). Devolve quantas continuam vivas.
fn threads_vivas() -> usize {
    let mut vivas = THREADS.lock().unwrap_or_else(|e| e.into_inner());
    let mut i = 0;
    while i < vivas.len() {
        if vivas[i].is_finished() {
            let _ = vivas.swap_remove(i).join();
        } else {
            i += 1;
        }
    }
    vivas.len()
}

/// Uma thread deste mod: sempre por aqui, nunca `std::thread::spawn` direto, para a troca
/// a quente esperar por ela.
fn em_thread<F: FnOnce() + Send + 'static>(f: F) {
    threads_vivas();
    let nova = std::thread::spawn(f);
    THREADS.lock().unwrap_or_else(|e| e.into_inner()).push(nova);
}

/// O hospedeiro pode descarregar esta DLL agora? Só sem nenhuma thread nossa viva.
#[unsafe(no_mangle)]
pub extern "C" fn larp_mod_can_unload() -> bool {
    threads_vivas() == 0
}

/// Copia memória do próprio processo sem risco de falta de página: se a
/// região sumiu no meio, a cópia só falha.
fn copiar(de: usize, para: &mut [u8]) -> bool {
    let mut lidos = 0usize;
    // SAFETY: o sistema confere o endereço de origem; o destino é nosso.
    unsafe { ReadProcessMemory(GetCurrentProcess(), de as *const u8, para.as_mut_ptr(), para.len(), &mut lidos) != 0 && lidos == para.len() }
}

/// Procura `alvo` em toda a memória legível do processo, numa thread à parte
/// (só cópias seguras). Devolve os endereços achados, até `limite`.
fn procurar_bytes(alvo: [u8; 16], limite: usize) -> Vec<(usize, [u8; 0x80])> {
    let mut achados = Vec::new();
    let mut em = 0x1_0000usize;
    let mut bloco = vec![0u8; 1 << 20];
    while em < 0x7FFF_FFFF_0000 && achados.len() < limite {
        let Some(r) = regiao(em) else { break };
        let fim = r.base + r.tamanho;
        if r.estado == EM_USO && r.protecao & LEGIVEL != 0 && r.protecao & GUARDA == 0 {
            let mut aqui = r.base;
            while aqui < fim && achados.len() < limite {
                let n = (fim - aqui).min(bloco.len());
                if copiar(aqui, &mut bloco[..n]) {
                    let mut i = 0;
                    while i + 16 <= n {
                        if bloco[i] == alvo[0] && bloco[i..i + 16] == alvo {
                            let onde = aqui + i;
                            let mut volta = [0u8; 0x80];
                            copiar(onde - 0x40, &mut volta);
                            achados.push((onde, volta));
                            if achados.len() >= limite {
                                break;
                            }
                        }
                        i += 4;
                    }
                }
                // Sobrepõe 16 bytes para não perder um achado na emenda.
                aqui += if n > 16 { n - 16 } else { n };
            }
        }
        em = fim.max(em + 0x1000);
    }
    achados
}

/// LEONIDA 20/12: procura valores de 32 bits (alinhados em 4) em toda a memória legível do
/// processo, numa thread à parte (só cópias seguras). Para cada achado, até `limite` por
/// valor: o valor, onde, e os bytes de -0x60 a +0xA0 em volta. Serve para achar a tabela de
/// versões (presets) dos carros a partir de uma versão conhecida.
fn procurar_u32(alvos: &[u32], limite: usize) -> Vec<(u32, usize, [u8; 0x100])> {
    let mut achados: Vec<(u32, usize, [u8; 0x100])> = Vec::new();
    let mut quantos = vec![0usize; alvos.len()];
    let mut em = 0x1_0000usize;
    let mut bloco = vec![0u8; 1 << 20];
    let meu = bloco.as_ptr() as usize;
    while em < 0x7FFF_FFFF_0000 {
        let Some(r) = regiao(em) else { break };
        let fim = r.base + r.tamanho;
        // Só memória privada (0x20000): os arquivos mapeados do jogo são dezenas de GB lidos do disco.
        if r.estado == EM_USO && r.tipo == 0x2_0000 && r.protecao & LEGIVEL != 0 && r.protecao & GUARDA == 0 {
            let mut aqui = r.base;
            while aqui < fim {
                let n = (fim - aqui).min(bloco.len());
                // O nosso próprio bloco de cópia não conta.
                let e_o_meu = meu < aqui + n && aqui < meu + bloco.len();
                if !e_o_meu && copiar(aqui, &mut bloco[..n]) {
                    let mut i = 0;
                    while i + 4 <= n {
                        let v = u32::from_le_bytes([bloco[i], bloco[i + 1], bloco[i + 2], bloco[i + 3]]);
                        for (k, alvo) in alvos.iter().enumerate() {
                            if v == *alvo && quantos[k] < limite {
                                quantos[k] += 1;
                                let onde = aqui + i;
                                let mut volta = [0u8; 0x100];
                                copiar(onde - 0x60, &mut volta);
                                achados.push((v, onde, volta));
                            }
                        }
                        i += 4;
                    }
                }
                aqui += n;
            }
        }
        em = fim.max(em + 0x1000);
    }
    achados
}

/// `MEMORY_BASIC_INFORMATION`.
#[repr(C)]
#[derive(Default)]
struct Regiao {
    base: usize,
    base_da_reserva: usize,
    protecao_da_reserva: u32,
    particao: u16,
    tamanho: usize,
    estado: u32,
    protecao: u32,
    tipo: u32,
}

const EM_USO: u32 = 0x1000;
const LEGIVEL: u32 = 0x02 | 0x04 | 0x08 | 0x20 | 0x40 | 0x80;
const GUARDA: u32 = 0x100;

/// A região de memória que contém `em`, se der para ler nela.
fn regiao(em: usize) -> Option<Regiao> {
    let mut r = Regiao::default();
    // SAFETY: consulta do nosso próprio espaço de endereços para o nosso buffer.
    let n = unsafe { VirtualQuery(em as *const u8, &mut r, size_of::<Regiao>()) };
    (n != 0).then_some(r)
}

/// Se os `tamanho` bytes a partir de `em` podem ser lidos.
fn legivel(em: usize, tamanho: usize) -> bool {
    regiao(em).is_some_and(|r| {
        r.estado == EM_USO
            && r.protecao & LEGIVEL != 0
            && r.protecao & GUARDA == 0
            && em + tamanho <= r.base + r.tamanho
    })
}

/// Se em `base` começa o executável deste build.
fn e_o_jogo(base: usize) -> bool {
    if !legivel(base, 0x1000) {
        return false;
    }
    // SAFETY: a primeira página de `base` pode ser lida (conferido acima), e
    // `pe` é mantido dentro dela.
    unsafe {
        if (base as *const u16).read_unaligned() != 0x5A4D {
            return false;
        }
        let pe = ((base + 0x3C) as *const u32).read_unaligned() as usize;
        pe < 0xF00
            && ((base + pe) as *const u32).read_unaligned() == 0x4550
            && ((base + pe + 8) as *const u32).read_unaligned() == CARIMBO
            && ((base + pe + 0x50) as *const u32).read_unaligned() == TAMANHO
    }
}

/// Procura o jogo na memória: pelo nome que o larp dá a ele, na base que o
/// executável pede e, se `tudo`, em toda a memória (demora: só a pedido).
fn procurar(tudo: bool) -> Option<usize> {
    // SAFETY: um módulo carregado, pelo nome.
    let pelo_nome = unsafe { GetModuleHandleA(c"larp-image-b99f876b74d4a77f.dll".as_ptr().cast()) };
    if pelo_nome != 0 && e_o_jogo(pelo_nome) {
        return Some(pelo_nome);
    }
    if e_o_jogo(BASE_PEDIDA) {
        return Some(BASE_PEDIDA);
    }
    if !tudo {
        return None;
    }
    let mut em = 0x1_0000usize;
    while em < 0x7FFF_FFFF_0000 {
        let r = regiao(em)?;
        if r.estado == EM_USO && r.tamanho >= 0x1000 && e_o_jogo(r.base) {
            return Some(r.base);
        }
        em = r.base + r.tamanho.max(0x1000);
    }
    None
}

/// A base do jogo, depois de conferida (0: ainda não).
static BASE: AtomicUsize = AtomicUsize::new(0);

/// O jogo deste build, com as funções conferidas.
#[derive(Clone, Copy)]
struct Jogo {
    base: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Saldo {
    carteira: i64,
    banco: i64,
    cofre: i64,
}

impl Jogo {
    /// O jogo, se já foi achado e conferido; `tudo` procura na memória toda.
    fn achar(tudo: bool) -> Result<Jogo, &'static str> {
        let conhecida = BASE.load(Ordering::Relaxed);
        if conhecida != 0 {
            return Ok(Jogo { base: conhecida });
        }
        let base = procurar(tudo).ok_or("jogo deste build não achado na memória")?;
        let funcoes = COMECOS.iter().all(|(rva, bytes)| {
            legivel(base + rva, bytes.len())
                // SAFETY: os bytes podem ser lidos (conferido na linha acima).
                && unsafe { std::slice::from_raw_parts((base + rva) as *const u8, bytes.len()) } == bytes
        });
        if !funcoes {
            return Err("uma função do jogo não é a esperada");
        }
        if !legivel(base + JOGADOR, 8) || !legivel(base + SEM_TRANSACAO, 4) || !legivel(base + GUID_VAZIO, 16) {
            return Err("os dados do jogo não estão onde eram esperados");
        }
        BASE.store(base, Ordering::Relaxed);
        Ok(Jogo { base })
    }

    /// Quanto o jogador local tem, pelas funções com que o próprio jogo lê.
    /// Só na thread do jogo (um tick).
    /// Avisa quem mostra dinheiro dos saldos de agora, como o jogo faz
    /// depois de uma compra.
    fn avisar(self) {
        let ler = |rva: usize| {
            // SAFETY: como em `saldo`.
            unsafe { std::mem::transmute::<usize, unsafe extern "C" fn() -> i64>(self.base + rva)() }
        };
        let (total, carteira, cofre, banco) = (ler(LER_TOTAL), ler(LER_CARTEIRA), ler(LER_COFRE), ler(LER_BANCO));
        // SAFETY: função do jogo conferida em `achar`, com os quatro saldos
        // na mesma ordem em que o jogo a chama.
        unsafe { std::mem::transmute::<usize, unsafe extern "C" fn(i64, i64, i64, i64)>(self.base + AVISAR)(total, carteira, cofre, banco) };
    }

    fn saldo(self) -> Saldo {
        let ler = |rva: usize| {
            // SAFETY: função do jogo conferida em `achar`, sem argumentos, que
            // devolve 0 quando não há jogador ou inventário.
            unsafe { std::mem::transmute::<usize, unsafe extern "C" fn() -> i64>(self.base + rva)() }
        };
        Saldo { carteira: ler(LER_CARTEIRA), banco: ler(LER_BANCO), cofre: ler(LER_COFRE) }
    }

    /// Quem recebe as transações do inventário do jogador local.
    ///
    /// # Safety
    /// Só na thread do jogo, com as funções conferidas em `achar`.
    unsafe fn transacoes(self) -> Result<usize, &'static str> {
        // SAFETY: as mesmas leituras do código do jogo, cada ponteiro conferido antes.
        unsafe {
            let jogador = ((self.base + JOGADOR) as *const usize).read();
            if jogador == 0 || !legivel(jogador + JOGADOR_PERSONAGEM, 4) {
                return Err("o jogo ainda não tem jogador");
            }
            let personagem = ((jogador + JOGADOR_PERSONAGEM) as *const u32).read();
            let inventario_de = std::mem::transmute::<usize, unsafe extern "C" fn(u32) -> usize>(self.base + INVENTARIO_DE);
            let inventario = inventario_de(personagem);
            if inventario == 0 || !legivel(inventario + TRANSACOES_EM, 8) {
                return Err("o personagem não tem inventário");
            }
            let transacoes = ((inventario + TRANSACOES_EM) as *const usize).read();
            if transacoes == 0 { Err("o inventário não aceita transações agora") } else { Ok(transacoes) }
        }
    }

    /// Pede ao jogo `valor` a mais na carteira, como o jogo faz quando entrega
    /// dinheiro. O saldo muda um instante depois. Só na thread do jogo.
    fn somar(self, valor: i64) -> Result<(), &'static str> {
        if valor <= 0 || valor > MAXIMO as i64 {
            return Err("valor fora do limite");
        }
        self.dar(DINHEIRO, valor)
    }

    /// Pede ao jogo `quantidade` de `item` para o personagem; o jogo o guarda
    /// no lugar padrão do item. Só na thread do jogo.
    fn dar(self, item: u32, quantidade: i64) -> Result<(), &'static str> {
        // SAFETY: a chamada que o jogo faz, com os mesmos argumentos; funções
        // conferidas em `achar`.
        unsafe {
            let transacoes = self.transacoes()?;
            let nenhuma = ((self.base + SEM_TRANSACAO) as *const u32).read();
            let mut feito = nenhuma;
            let sinal = 0u8;
            let somar = std::mem::transmute::<usize, unsafe extern "C" fn(usize, *mut u32, u32, i64, u32, *const u8)>(
                self.base + SOMAR,
            );
            somar(transacoes, &mut feito, item, quantidade, MOTIVO, &sinal);
            if feito == nenhuma { Err("o jogo recusou o pedido") } else { Ok(()) }
        }
    }

    /// Pede ao jogo `valor` a menos na carteira, pela função com que o jogo
    /// tira parte de um item. Só quando a carteira tem mais do que `valor`
    /// (tirar tudo é outra função do jogo, ainda não usada). Só na thread do jogo.
    fn tirar(self, valor: i64) -> Result<(), &'static str> {
        if valor <= 0 || valor >= self.saldo().carteira {
            return Err("a carteira precisa ter mais do que o valor a tirar");
        }
        type Tirar = unsafe extern "C" fn(usize, *mut u32, u32, i64, u32, u32, *const u8, u32);
        // SAFETY: a chamada que o jogo faz, com os mesmos argumentos; função
        // conferida em `achar`.
        unsafe {
            let transacoes = self.transacoes()?;
            let nenhuma = ((self.base + SEM_TRANSACAO) as *const u32).read();
            let mut feito = nenhuma;
            let sinal = SINAL_DE_TIRAR;
            std::mem::transmute::<usize, Tirar>(self.base + TIRAR)(
                transacoes, &mut feito, DINHEIRO, valor, DE_ONDE, MOTIVO_DE_TIRAR, &sinal, 0,
            );
            if feito == nenhuma { Err("o jogo recusou a retirada") } else { Ok(()) }
        }
    }

    /// Pede ao jogo `valor` a mais no banco: os passos da função de somar, com
    /// o compartimento do banco no lugar do padrão. Devolve em quantos lugares
    /// do banco o valor coube. Só na thread do jogo.
    fn somar_no_banco(self, valor: i64) -> Result<u32, &'static str> {
        if valor <= 0 || valor > MAXIMO as i64 {
            return Err("valor fora do limite");
        }
        let vaga = self.banco(valor, false)?;
        Ok(vaga.lugares)
    }

    /// Pergunta ao banco do jogo onde cabem `valor` e, se não for `so_olhar`,
    /// deposita. Olhando, a transação é aberta e desfeita sem pedido nenhum.
    fn banco(self, valor: i64, so_olhar: bool) -> Result<Vaga, &'static str> {
        self.guardar(DINHEIRO, BANCO, valor, so_olhar)
    }

    /// Pergunta onde cabem `valor` de `item` no compartimento `onde` e, se
    /// não for `so_olhar`, guarda lá.
    fn guardar(self, item: u32, onde: u32, valor: i64, so_olhar: bool) -> Result<Vaga, &'static str> {
        type Abrir = unsafe extern "C" fn(usize, u32, u8, u32) -> usize;
        type AcharLugares = unsafe extern "C" fn(usize, u32, i64, *mut Lugares, usize, u64) -> u8;
        type Montar = unsafe extern "C" fn(*mut Pedido, u32, i64, *const u8, u32, u8, u32, *mut Guid, u64, u8);
        type Juntar = unsafe extern "C" fn(usize, *mut Pedido, u8);
        type Soltar = unsafe extern "C" fn(*mut Pedido);
        type Fechar = unsafe extern "C" fn(usize, *mut u32, *mut usize);
        type Desistir = unsafe extern "C" fn(usize, u32) -> usize;
        // SAFETY: a mesma ordem de chamadas e os mesmos argumentos da função de
        // somar do jogo (conferida em `achar`), na thread do jogo.
        unsafe {
            let transacoes = self.transacoes()?;
            let compartimento =
                std::mem::transmute::<usize, unsafe extern "C" fn(u32) -> usize>(self.base + COMPARTIMENTO_DE)(onde);
            if compartimento == 0 {
                return Err("o jogo não conhece o compartimento do banco");
            }
            let nenhuma = ((self.base + SEM_TRANSACAO) as *const u32).read();
            let mut feito = nenhuma;
            let mut transacao = std::mem::transmute::<usize, Abrir>(self.base + ABRIR)(transacoes, MOTIVO, 0, 0);
            if transacao == 0 {
                return Err("o jogo não abriu a transação");
            }
            let mut lugares = Lugares { cabem: 4, quantos: 0, itens: std::ptr::null_mut(), aqui: [0; LUGAR * 4] };
            lugares.itens = lugares.aqui.as_mut_ptr();
            let coube = std::mem::transmute::<usize, AcharLugares>(self.base + LUGARES)(
                transacoes, item, valor, &mut lugares, compartimento, 0,
            );
            let quantos = if coube != 0 { lugares.quantos } else { 0 };
            let mut pedido = Pedido([0; 0x400]);
            let mut cabe_ao_todo = 0i64;
            for i in 0..quantos as usize {
                let lugar = lugares.itens.add(i * LUGAR);
                let vaga = (lugar.add(0x30) as *const u32).read_unaligned();
                let dono = (lugar as *const usize).read_unaligned();
                let destino = (lugar.add(8) as *const usize).read_unaligned();
                let cabe = (lugar.add(0x20) as *const i64).read_unaligned();
                if vaga == 0 || dono == 0 || destino == 0 || cabe <= 0 {
                    continue;
                }
                cabe_ao_todo += cabe;
                if so_olhar {
                    continue;
                }
                let mut guid = Guid(((self.base + GUID_VAZIO) as *const [u8; 16]).read_unaligned());
                std::mem::transmute::<usize, Montar>(self.base + PEDIDO)(
                    &mut pedido, item, cabe, lugar, vaga, 0, MOTIVO, &mut guid, 0, 1,
                );
                std::mem::transmute::<usize, Juntar>(self.base + JUNTAR)(transacao, &mut pedido, 0);
                std::mem::transmute::<usize, Soltar>(self.base + SOLTAR)(&mut pedido);
            }
            if ((transacao + PEDIDOS_EM) as *const u32).read_unaligned() != 0 {
                std::mem::transmute::<usize, Fechar>(self.base + FECHAR)(transacoes, &mut feito, &mut transacao);
            } else {
                // Nada a fazer: a transação é desfeita, como o jogo faz
                // (a 4ª função da tabela dela, com 1).
                let tabela = (transacao as *const usize).read();
                let desistir = std::mem::transmute::<usize, Desistir>(((tabela + 0x18) as *const usize).read());
                desistir(transacao, 1);
            }
            // O jogo reservou mais lugares do que os quatro daqui: devolve.
            if !lugares.itens.is_null() && lugares.itens != lugares.aqui.as_mut_ptr() {
                std::mem::transmute::<usize, unsafe extern "C" fn(*mut u8)>(self.base + LIBERAR)(lugares.itens);
            }
            let vaga = Vaga { coube: coube != 0, lugares: quantos, achados: lugares.quantos, cabe: cabe_ao_todo };
            if so_olhar {
                return Ok(vaga);
            }
            if quantos == 0 {
                return Err("o banco deste jogo não tem onde guardar dinheiro (conta não aberta?)");
            }
            if feito == nenhuma { Err("o jogo recusou o depósito") } else { Ok(vaga) }
        }
    }
}

/// O que o banco respondeu a "onde cabem tantos dólares?".
struct Vaga {
    /// O jogo disse que cabe tudo.
    coube: bool,
    /// Lugares que valem (zero se não coube).
    lugares: u32,
    /// Lugares que o jogo listou, cabendo tudo ou não.
    achados: u32,
    /// Quanto cabe nos lugares que valem.
    cabe: i64,
}

/// Pergunta ao banco se cabe $1 (tem conta e caixa?) e quanto cabe de
/// $2.000.000 (o tamanho das caixas). Devolve se há lugar, e o texto.
fn olhar_banco() -> (bool, String) {
    let jogo = match Jogo::achar(false) {
        Ok(jogo) => jogo,
        Err(porque) => return (false, format!("jogo não achado ({porque})")),
    };
    let um = jogo.banco(1, true);
    let muito = jogo.banco(2_000_000, true);
    let texto = |v: &Result<Vaga, &'static str>| match v {
        Ok(v) => format!("coube={} lugares={} achados={} cabe {}", if v.coube { "sim" } else { "não" }, v.lugares, v.achados, dinheiro(v.cabe)),
        Err(porque) => format!("erro ({porque})"),
    };
    let tem = matches!(&um, Ok(v) if v.coube && v.lugares > 0);
    (tem, format!("$1: {} | $2.000.000: {}", texto(&um), texto(&muito)))
}

/// `1234567` como `$1.234.567`.
fn dinheiro(valor: i64) -> String {
    let digitos = valor.unsigned_abs().to_string();
    let mut texto = String::new();
    for (i, c) in digitos.chars().enumerate() {
        if i != 0 && (digitos.len() - i) % 3 == 0 {
            texto.push('.');
        }
        texto.push(c);
    }
    format!("{}${texto}", if valor < 0 { "-" } else { "" })
}

/// O que mudou de `antes` para `agora`, numa linha.
fn mudanca(antes: Saldo, agora: Saldo) -> String {
    let partes = [("Carteira", antes.carteira, agora.carteira), ("Banco", antes.banco, agora.banco), ("Cofre", antes.cofre, agora.cofre)];
    partes
        .iter()
        .filter(|(_, a, n)| a != n)
        .map(|(nome, a, n)| {
            let diferenca = n - a;
            let sinal = if diferenca > 0 { "+" } else { "" };
            format!("{nome}: {} -> {} ({sinal}{})", dinheiro(*a), dinheiro(*n), dinheiro(diferenca))
        })
        .collect::<Vec<_>>()
        .join(" | ")
}

/// Uma linha no log do larp e no `dinheiro.log` do mod.
fn anotar(m: &Mod, texto: &str) {
    m.log(texto);
    let pasta = m.data_dir();
    let _ = std::fs::create_dir_all(&pasta);
    if let Ok(mut arquivo) = std::fs::OpenOptions::new().create(true).append(true).open(pasta.join("dinheiro.log")) {
        let segundos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let _ = writeln!(arquivo, "{segundos} {texto}");
    }
}

/// O banco de dados de itens do jogo: +58h/+60h os itens (68h bytes cada, o
/// nome no começo), +B0h/+B8h os compartimentos (20h bytes cada).
const ITENS: usize = 0x0ABB_75A0;

/// Os compartimentos de dinheiro, para o diagnóstico.
const COMPARTIMENTOS: [(&str, u32); 5] =
    [("carteira", 0x96F2_DE61), ("banco", BANCO), ("banco2", 0x3CC9_BCDC), ("cofre", 0xA176_8710), ("casas", 0x0606_76CB)];

/// `tamanho` bytes a partir de `em`, em hexadecimal; vazio se não der para ler.
fn hex(em: usize, tamanho: usize) -> String {
    if em < 0x1_0000 || !legivel(em, tamanho) {
        return String::new();
    }
    // SAFETY: conferido acima que os bytes podem ser lidos.
    let bytes = unsafe { std::slice::from_raw_parts(em as *const u8, tamanho) };
    bytes.chunks(4).map(|c| c.iter().map(|b| format!("{b:02x}")).collect::<String>()).collect::<Vec<_>>().join(" ")
}

/// O valor de 8 bytes em `em`, se der para ler.
fn ponteiro(em: usize) -> Option<usize> {
    // SAFETY: lido só se a memória puder ser lida.
    (em >= 0x1_0000 && legivel(em, 8)).then(|| unsafe { (em as *const usize).read_unaligned() })
}

/// Anota `tamanho` bytes de `em` e, até `fundo` níveis, o que cada ponteiro
/// ali dentro aponta. Só leitura.
fn despejar(m: &Mod, nome: &str, em: usize, tamanho: usize, fundo: u32) {
    let texto = hex(em, tamanho);
    if texto.is_empty() {
        return;
    }
    anotar(m, &format!("D {nome} @{em:x}: {texto}"));
    if fundo == 0 {
        return;
    }
    for i in (0..tamanho).step_by(8) {
        if let Some(alvo) = ponteiro(em + i)
            && alvo > 0x1_0000_0000
            && alvo < 0x7FFF_FFFF_0000
            && legivel(alvo, 0x40)
        {
            despejar(m, &format!("{nome}+{i:x}"), alvo, 0x60, fundo - 1);
        }
    }
}

/// Anota como o jogo define o dinheiro e os compartimentos dele. Só leitura.
fn diagnostico(m: &Mod, base: usize) {
    let Some(banco) = ponteiro(base + ITENS).filter(|b| legivel(*b, 0xC0)) else {
        anotar(m, "D sem banco de dados de itens");
        return;
    };
    // SAFETY: `banco` pode ser lido até C0h (conferido acima).
    let (itens, n_itens, comps, n_comps) = unsafe {
        (
            ((banco + 0x58) as *const usize).read_unaligned(),
            ((banco + 0x60) as *const u16).read_unaligned() as usize,
            ((banco + 0xB0) as *const usize).read_unaligned(),
            ((banco + 0xB8) as *const u16).read_unaligned() as usize,
        )
    };
    anotar(m, &format!("D banco de dados @{banco:x}: {n_itens} itens, {n_comps} compartimentos"));
    if legivel(itens, n_itens * 0x68) {
        for i in 0..n_itens {
            let e = itens + i * 0x68;
            // SAFETY: dentro da lista conferida acima.
            if unsafe { (e as *const u32).read_unaligned() } == DINHEIRO {
                despejar(m, "item dinheiro", e, 0x68, 2);
            }
        }
    }
    if legivel(comps, n_comps * 0x20) {
        for (nome, hash) in COMPARTIMENTOS {
            for i in 0..n_comps {
                let e = comps + i * 0x20;
                // SAFETY: dentro da lista conferida acima.
                if unsafe { (e as *const u32).read_unaligned() } == hash {
                    despejar(m, nome, e, 0x20, 2);
                }
            }
        }
    }
}

/// A ficha de `item` no banco de dados de itens do jogo, se ele existe.
fn ficha(base: usize, item: u32) -> Option<usize> {
    let banco = ponteiro(base + ITENS).filter(|b| legivel(*b, 0xC0))?;
    // SAFETY: `banco` pode ser lido até C0h (conferido acima).
    let (itens, n_itens) = unsafe {
        (((banco + 0x58) as *const usize).read_unaligned(), ((banco + 0x60) as *const u16).read_unaligned() as usize)
    };
    if !legivel(itens, n_itens * 0x68) {
        return None;
    }
    // SAFETY: dentro da lista conferida acima.
    (0..n_itens).map(|i| itens + i * 0x68).find(|e| unsafe { (*e as *const u32).read_unaligned() } == item)
}

/// As teclas do painel: (tecla, valor, se vai para o banco).
const ACOES: [(char, i64, bool); 4] = [('1', 500, false), ('2', 5_000, false), ('3', 500, true), ('4', 5_000, true)];

fn main(m: Mod) {
    let t = m.clone();
    // Scripts da história a poupar no modo livre: a regra do FasterMP lê esta
    // variável quando encerra os scripts, ao carregar o mundo; por isso vale
    // desde já, antes do mundo.
    // Só na DLL de teste (plano 010): na dos jogadores, qualquer um criaria o arquivo.
    if cfg!(feature = "teste")
        && let Ok(lista) = std::fs::read_to_string(m.data_dir().join("liberar.txt"))
    {
        let lista = lista.trim().to_owned();
        if !lista.is_empty() {
            // SAFETY: no começo do mod, antes de qualquer tick.
            unsafe { std::env::set_var("LARP_FREEMODE_ALLOW", &lista) };
            anotar(&m, &format!("scripts liberados no modo livre ao abrir: [{lista}]"));
        }
    }
    let mut aberto = false;
    // A leitura já foi provada no jogo: começa sozinha.
    let mut ligado = true;
    // O diagnóstico já foi anotado em 19/12; `false` aqui anota de novo.
    let mut diagnosticado = true;
    let mut procurou = false;
    let mut visto: Option<Saldo> = None;
    let mut problema: &'static str = "";
    let mut ler_em = 0.0f64;
    let mut recado: Option<(String, Tone, f64)> = None;
    // Abrindo a conta do banco: o passo e quando dá-lo (um item por vez, com
    // tempo para o jogo guardar o anterior).
    let mut abrindo: Option<(usize, f64)> = None;
    let mut tem_lugar = false;
    let mut pedido_em = 0.0;
    let mut fila_armas = armas::Fila::default();
    // LEONIDA 20/12 (plano 010): a apresentação à ponte (sem ela o servidor não deixa jogar).
    let mut presenca_em = 0.0f64;
    let presenca: std::sync::Arc<std::sync::Mutex<Option<Result<(), String>>>> = Default::default();
    let mut presenca_no_ar = false;
    let mut presenca_antes: Option<bool> = None;
    let mut limpeza = pedestres::Limpeza::default();
    // A base do jogo para a lista de pedestres: None ainda não olhou; Some(None) não confere.
    let mut lista_pedestres: Option<Option<usize>> = None;
    // Fardas (20/12): até quando vigiar os bonecos perto, e as peças já lidas por modelo.
    let mut fardas_ate = 0.0f64;
    let mut fardas_lidas: Vec<(u64, Vec<Peca>)> = Vec::new();
    let mut olhou_banco = false;
    let mut guarda = Guarda::abrir(&m);
    let mut vestir_em = 0.0f64;
    let mut ped_visto = larp_mod_api::Guid::NONE;
    let mut historia = false;
    let mut historia_em = 0.0f64;
    let mut estavel: Option<(f64, Vec<u32>)> = None;
    let mut normal: Option<Vec<Peca>> = None;
    let mut desenhado_agora: Option<Vec<Peca>> = None;
    let mut corpo_desde = 0.0f64;
    let mut pendente: Option<(Vec<Peca>, f64)> = None;
    // Inventário no momento do pagamento, quando, e quantas comparações já.
    let mut inv_pago: Option<(Vec<vestir::Guardado>, f64, usize)> = None;
    let mut inv_visto: Option<Vec<vestir::Guardado>> = None;
    // Quando a carteira caiu pela última vez. Item novo no inventário só é
    // compra perto de um pagamento: o save carrega roupas aos poucos depois de
    // entrar, e elas não são compras.
    let mut pagou_em: f64 = f64::NEG_INFINITY;
    let mut inv_em = 0.0f64;
    // Cópias do nosso boneco por perto (provador, cadeira do barbeiro): o que
    // elas têm a mais que nós.
    let mut copia_extras: Vec<Peca> = Vec::new();
    let mut perto_em = 0.0f64;
    let mut copias_perto = 0usize;
    // A última lista de peças mandada ao servidor, e quando pode ir outra.
    let mut enviado = String::new();
    let mut enviar_em = 0.0f64;
    let achados_guid: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
    // Dinheiro ligado ao servidor (o servidor manda): a carteira do jogo fica igual à do
    // personagem no RP, e cada gasto numa loja do jogo vai assinado para o servidor
    // descontar. Dinheiro que o jogo der sozinho volta ao valor do servidor.
    type RespSaldo = Result<Option<envio::SaldoDoServidor>, String>;
    let resposta_saldo: std::sync::Arc<std::sync::Mutex<Option<(f64, RespSaldo)>>> = Default::default();
    let resposta_gasto: std::sync::Arc<std::sync::Mutex<Option<(u64, Result<(), String>)>>> = Default::default();
    let mut saldo_em = 0.0f64;
    let mut saldo_no_ar = false;
    let mut gastos: Vec<(i64, u64)> = Vec::new(); // (valor, quando em ms: o id do gasto)
    let mut gasto_no_ar = false;
    let mut gasto_em = 0.0f64;
    let mut gasto_confirmado_em = f64::NEG_INFINITY;
    let mut alvo: Option<(i64, f64)> = None; // carteira que a DLL pediu ao jogo, e até quando esperar
    let mut diferente_vezes = 0u32;
    let mut servidor_personagem = String::new();
    let mut dinheiro_recado = String::new();
    // Scripts do jogo: anota o primeiro pedido de início de cada um e barra os que
    // estão em `barrar_scripts.txt` (um código hex por linha; # comenta). Feito para o
    // reparo no posto, que derruba o jogo dentro do script. O filtro roda no meio da
    // atualização dos scripts: nada de nativas nem arquivo ali, só a lista em memória.
    let barrados: std::sync::Arc<std::sync::RwLock<Vec<u32>>> = Default::default();
    let mut barrar_em = 0.0f64;
    let mut barrar_texto = String::new();
    {
        let recado = achados_guid.clone();
        let barrados = barrados.clone();
        let mut vistos: std::collections::HashMap<u32, u32> = std::collections::HashMap::new();
        m.on_script_start(move |h| {
            let barra = barrados.read().map(|b| b.contains(&h)).unwrap_or(false);
            let vezes = vistos.entry(h).or_insert(0);
            *vezes += 1;
            if (*vezes == 1 || (barra && *vezes <= 5))
                && let Ok(mut v) = recado.try_lock()
            {
                v.push(format!("script {h:08x}: {}", if barra { "BARRADO (barrar_scripts.txt)" } else { "pediu para começar" }));
            }
            !barra
        });
    }
    m.on_tick(move || {
        let t = &t;
        if t.seconds() >= barrar_em {
            barrar_em = t.seconds() + 5.0;
            // Sem o arquivo (o PC de um jogador comum), vale a lista padrão: a bomba do jogo
            // (abastecer e reparar), cujo reparo derruba o jogo. O posto é o nosso (leonida_posto).
            let texto = std::fs::read_to_string(t.data_dir().join("barrar_scripts.txt"))
                .unwrap_or_else(|_| "9866af61 # bomba do posto do jogo\n".to_string());
            if texto != barrar_texto {
                let lista: Vec<u32> = texto
                    .lines()
                    .map(|l| l.split('#').next().unwrap_or("").trim())
                    .filter_map(|l| u32::from_str_radix(l.trim_start_matches("0x"), 16).ok())
                    .collect();
                anotar(t, &format!("scripts barrados: {}", lista.iter().map(|h| format!("{h:08x}")).collect::<Vec<_>>().join(" ")));
                if let Ok(mut b) = barrados.write() {
                    *b = lista;
                }
                barrar_texto = texto;
            }
        }
        if let Some((passo, quando)) = abrindo
            && t.seconds() >= quando
        {
            let mut espera = 0.0;
            let mut fim = false;
            if passo == 0 {
                if let Ok(j) = Jogo::achar(false) {
                    for (item, nome) in CONTA_E_CAIXAS {
                        match ficha(j.base, item) {
                            Some(e) => despejar(t, nome, e, 0x68, 2),
                            None => anotar(t, &format!("D {nome}: não existe no banco de itens")),
                        }
                    }
                }
                anotar(
                    t,
                    &format!(
                        "nativas de inventário neste build: inventário do personagem {}, quantidade do item {}",
                        if t.native_exists(INVENTARIO_DO_PERSONAGEM) { "existe" } else { "não existe" },
                        if t.native_exists(QUANTIDADE_DO_ITEM) { "existe" } else { "não existe" },
                    ),
                );
            }
            match ABRIR_CONTA.get(passo).copied() {
                Some(Passo::Olhar) => {
                    let (tem, texto) = olhar_banco();
                    tem_lugar = tem;
                    anotar(t, &format!("abrir conta, passo {}: banco: {texto}", passo + 1));
                    if passo == 0 && tem {
                        anotar(t, "abrir conta: a conta já estava aberta, nada foi pedido");
                        fim = true;
                    }
                }
                Some(dar @ (Passo::DarSeFalta(qual) | Passo::DarSeAberto(qual))) => {
                    let (item, nome) = CONTA_E_CAIXAS[qual];
                    let fazer = if matches!(dar, Passo::DarSeFalta(_)) { !tem_lugar } else { tem_lugar };
                    let achado = Jogo::achar(false).ok().and_then(|j| ficha(j.base, item));
                    if fazer && achado.is_none() {
                        anotar(t, &format!("abrir conta, passo {}: {nome}: o jogo não tem esse item, pulado", passo + 1));
                    } else if fazer {
                        let texto = match Jogo::achar(false).and_then(|j| j.dar(item, 1)) {
                            Ok(()) => "pedido aceito".to_owned(),
                            Err(porque) => format!("recusado ({porque})"),
                        };
                        anotar(t, &format!("abrir conta, passo {}: {nome}: {texto}", passo + 1));
                        // A conta leva um tempo para ser guardada.
                        espera = if qual == 0 { 3.0 } else { 0.8 };
                    } else {
                        anotar(t, &format!("abrir conta, passo {}: {nome}: pulado", passo + 1));
                    }
                }
                None => fim = true,
            }
            if fim {
                let (tem, texto) = olhar_banco();
                tem_lugar = tem;
                anotar(t, &format!("abrir conta, fim: banco: {texto}"));
                recado = Some(if tem_lugar {
                    ("Banco aberto. Aperte 3 para somar $500 no banco.".to_owned(), Tone::Good, t.seconds() + 12.0)
                } else {
                    ("O jogo não abriu a conta do banco.".to_owned(), Tone::Warn, t.seconds() + 12.0)
                });
                abrindo = None;
            } else {
                abrindo = Some((passo + 1, t.seconds() + espera));
            }
        }
        if cfg!(feature = "teste") && t.key_pressed(vk::F7) {
            aberto = !aberto;
            t.capture_input(aberto);
            if aberto {
                ligado = true;
                ler_em = 0.0;
            } else {
                t.hide_panel(Surface::Menu);
            }
        }
        // Roupa e cabelo comprados: lê o desenhado a cada meio segundo.
        if t.seconds() >= vestir_em {
            vestir_em = t.seconds() + 0.5;
            let jogo = Jogo::achar(false).ok();
            let ped = game::player_ped(t);
            let lido = jogo.zip(ped).and_then(|(j, p)| vestir::desenhado(j.base, p).map(|d| (j, p, d)));
            // Corpo do modo história (o protagonista do save, antes de o servidor pôr o
            // personagem): centenas de itens no inventário, contra poucos no nosso. Nele
            // a DLL não veste, não aprende, não compra e não manda nada ao servidor.
            let lido = match lido {
                Some((j, p, d)) => {
                    if p != ped_visto || (historia && t.seconds() >= historia_em) {
                        historia_em = t.seconds() + 2.0;
                        let n = vestir::inventario(j.base, p).map_or(0, |i| i.len());
                        let era = historia && p == ped_visto;
                        historia = n > 100;
                        if historia && !era {
                            ped_visto = p;
                            inv_visto = None;
                            estavel = None;
                            anotar(t, &format!("roupas: corpo do modo história ({n} itens no inventário): a DLL não mexe nele"));
                        } else if !historia && era {
                            ped_visto = larp_mod_api::Guid::NONE; // agora é o nosso: corpo novo
                        }
                    }
                    if historia { None } else { Some((j, p, d)) }
                }
                None => None,
            };
            match lido {
                Some((j, p, (agora, ctx))) => {
                    if p != ped_visto {
                        // Corpo novo (troca do XEL, morte): tenta tudo de novo.
                        ped_visto = p;
                        guarda.tentativas.clear();
                        estavel = None;
                        normal = None;
                        corpo_desde = t.seconds();
                        anotar(t, &format!("roupas: corpo novo, {} peça(s) desenhada(s); guardadas: {}", agora.len(), lista(&guarda.pecas)));
                        let inv = vestir::inventario(j.base, p);
                        anotar(t, &format!("roupas: inventário do corpo: {}", inv.as_deref().map_or("não lido".to_owned(), |i| format!("{} item(ns), {} vestido(s)", i.len(), i.iter().filter(|g| g.vestido).count()))));
                    }
                    let itens: Vec<u32> = agora.iter().map(|p| p.item).collect();
                    // Guarda-roupa: cada item novo nele é uma roupa comprada.
                    if t.seconds() >= inv_em {
                        inv_em = t.seconds() + 2.0;
                        if let Some(inv) = vestir::inventario(j.base, p) {
                            if let Some(antes) = &inv_visto {
                                let novas: Vec<Peca> = inv
                                    .iter()
                                    .filter(|g| !g.vestido && g.lugar != LUGAR_BANCOS && g.item != DINHEIRO && !CONTA_E_CAIXAS.iter().any(|(i, _)| *i == g.item))
                                    .filter(|g| !antes.iter().any(|a| a.item == g.item))
                                    // A categoria de verdade só se sabe quando a peça
                                    // aparecer desenhada; até lá, a própria peça.
                                    .map(|g| Peca { item: g.item, cor: vestir::cor_normal(j.base, ctx, g.item), categoria: g.item })
                                    .collect();
                                // Marca de vestido que mudou: escolher uma roupa já comprada.
                                for g in &inv {
                                    if let Some(a) = antes.iter().find(|a| a.item == g.item && a.vestido != g.vestido) {
                                        anotar(t, &format!("roupas: {:08x}@{:08x} {}", g.item, g.lugar, if a.vestido { "deixou de estar vestido" } else { "passou a vestido" }));
                                    }
                                }
                                let escolhidas: Vec<Peca> = inv
                                    .iter()
                                    .filter(|g| g.vestido && g.lugar != LUGAR_BANCOS && !itens.contains(&g.item))
                                    .filter(|g| antes.iter().any(|a| a.item == g.item && !a.vestido))
                                    .map(|g| Peca { item: g.item, cor: vestir::cor_normal(j.base, ctx, g.item), categoria: g.item })
                                    .collect();
                                let novas: Vec<Peca> = novas.into_iter().chain(escolhidas).collect();
                                let perto_de_pagar = t.seconds() - pagou_em <= 20.0;
                                if !novas.is_empty() && (!perto_de_pagar || novas.len() > 6) {
                                    anotar(t, &format!(
                                        "roupas: {} item(ns) novo(s) no inventário ignorado(s) ({})",
                                        novas.len(),
                                        if perto_de_pagar { "muitos de uma vez" } else { "sem pagamento perto" },
                                    ));
                                } else if !novas.is_empty() {
                                    guarda.somar(&novas);
                                    guarda.gravar(t);
                                    guarda.tentativas.clear();
                                    estavel = None;
                                    anotar(t, &format!("roupas: COMPRADO (guarda-roupa) {}; guardadas: {}", lista(&novas), lista(&guarda.pecas)));
                                }
                            }
                            inv_visto = Some(inv);
                        }
                    }
                    // Peça guardada que apareceu desenhada: aprende a categoria e
                    // a cor dela (a mais nova de cada categoria fica).
                    let mut aprendeu = false;
                    for d in &agora {
                        if let Some(g) = guarda.pecas.iter_mut().find(|g| g.item == d.item && (g.categoria != d.categoria || (g.cor.is_none() && d.cor.is_some()))) {
                            g.categoria = d.categoria;
                            if g.cor.is_none() {
                                g.cor = d.cor;
                            }
                            aprendeu = true;
                        }
                    }
                    if aprendeu {
                        let todas = std::mem::take(&mut guarda.pecas);
                        guarda.somar(&todas);
                        guarda.gravar(t);
                        anotar(t, &format!("roupas: no corpo; guardadas: {}", lista(&guarda.pecas)));
                    }
                    // Depois do pagamento: o que entrou no inventário (ou passou a
                    // vestido) é o comprado.
                    if let Some((antes, quando, feitas)) = inv_pago.take() {
                        const ETAPAS: [f64; 3] = [2.0, 6.0, 15.0];
                        if t.seconds() - quando < ETAPAS[feitas] {
                            inv_pago = Some((antes, quando, feitas));
                        } else if let Some(depois) = vestir::inventario(j.base, p) {
                            let novos: Vec<vestir::Guardado> = depois.iter().filter(|d| !antes.iter().any(|a| a.item == d.item)).copied().collect();
                            let vestiu: Vec<u32> = depois.iter().filter(|d| d.vestido && antes.iter().any(|a| a.item == d.item && !a.vestido)).map(|d| d.item).collect();
                            let saiu: Vec<u32> = antes.iter().filter(|a| !depois.iter().any(|d| d.item == a.item)).map(|a| a.item).collect();
                            let hex = |v: &mut dyn Iterator<Item = u32>| v.map(|i| format!("{i:08x}")).collect::<Vec<_>>().join(" ");
                            anotar(t, &format!(
                                "roupas: inventário {} s depois de pagar: {} -> {} item(ns); novos {} | passou a vestido {} | saiu {}",
                                ETAPAS[feitas], antes.len(), depois.len(),
                                hex(&mut novos.iter().map(|g| g.item)), hex(&mut vestiu.iter().copied()), hex(&mut saiu.iter().copied()),
                            ));
                            let compradas: Vec<Peca> = novos
                                .iter()
                                .map(|g| (g.item, g.lugar))
                                .chain(vestiu.iter().filter_map(|i| depois.iter().find(|d| d.item == *i).map(|d| (d.item, d.lugar))))
                                .map(|(item, lugar)| Peca { item, cor: vestir::cor_normal(j.base, ctx, item), categoria: lugar })
                                .collect();
                            if compradas.len() > 6 {
                                anotar(t, &format!("roupas: {} item(ns) novo(s) depois de pagar ignorado(s) (muitos de uma vez)", compradas.len()));
                            } else if !compradas.is_empty() {
                                guarda.somar(&compradas);
                                guarda.gravar(t);
                                guarda.tentativas.clear();
                                anotar(t, &format!("roupas: COMPRADO (inventário) {}; guardadas: {}", lista(&compradas), lista(&guarda.pecas)));
                            }
                            if feitas + 1 < ETAPAS.len() {
                                inv_pago = Some((antes, quando, feitas + 1));
                            }
                        }
                    }
                    if t.seconds() >= perto_em {
                        perto_em = t.seconds() + 1.0;
                        let mut extras: Vec<Peca> = Vec::new();
                        let mut copias = 0;
                        if let (Some(aqui), Some(todos)) = (game::coords(t, p), vestir::bonecos(j.base)) {
                            let perto: Vec<_> = todos.into_iter().filter(|g| *g != p && game::coords(t, *g).is_some_and(|c| c.distance(aqui) < 8.0)).take(10).collect();
                            for g in perto {
                                let Some((dele, _)) = vestir::desenhado(j.base, g) else { continue };
                                let comuns = dele.iter().filter(|d| itens.contains(&d.item)).count();
                                if comuns * 10 < itens.len() * 6 {
                                    continue;
                                }
                                copias += 1;
                                for d in dele {
                                    if !itens.contains(&d.item) && !extras.iter().any(|e| e.item == d.item) {
                                        extras.push(d);
                                    }
                                }
                            }
                        }
                        if extras.iter().map(|e| e.item).ne(copia_extras.iter().map(|e| e.item)) {
                            anotar(t, &format!("roupas: cópia(s) perto: {copias}; têm a mais: {}", lista(&extras)));
                        }
                        copia_extras = extras;
                        copias_perto = copias;
                    }
                    if let Some(antes) = &desenhado_agora
                        && antes.iter().map(|p| p.item).ne(itens.iter().copied())
                    {
                        let saiu: Vec<Peca> = antes.iter().filter(|p| !itens.contains(&p.item)).copied().collect();
                        let entrou: Vec<Peca> = agora.iter().filter(|p| !antes.iter().any(|a| a.item == p.item)).copied().collect();
                        anotar(t, &format!("roupas: troca: saiu {} | entrou {}", lista(&saiu), lista(&entrou)));
                        // Duas guardadas que não cabem juntas: fica a comprada por último.
                        let pos = |i: u32| guarda.pecas.iter().position(|g| g.item == i);
                        let mut tirar: Vec<u32> = Vec::new();
                        for e in &entrou {
                            for s in &saiu {
                                if let (Some(pe), Some(ps)) = (pos(e.item), pos(s.item)) {
                                    tirar.push(if pe > ps { s.item } else { e.item });
                                }
                            }
                        }
                        if !tirar.is_empty() {
                            guarda.pecas.retain(|g| !tirar.contains(&g.item));
                            guarda.gravar(t);
                            anotar(t, &format!("roupas: não cabem juntas, fica a mais nova; saiu da lista {}", tirar.iter().map(|i| format!("{i:08x}")).collect::<Vec<_>>().join(" ")));
                        }
                        if let Some((retrato, quando)) = pendente.take() {
                            if t.seconds() - quando <= 120.0 {
                                let compradas: Vec<Peca> = retrato.iter().filter(|p| !itens.contains(&p.item)).copied().collect();
                                if compradas.is_empty() {
                                    pendente = Some((retrato, quando));
                                } else {
                                    guarda.somar(&compradas);
                                    guarda.gravar(t);
                                    guarda.tentativas.clear();
                                    anotar(t, &format!("roupas: COMPRADO {}; guardadas: {}", lista(&compradas), lista(&guarda.pecas)));
                                }
                            }
                        }
                    }
                    match &estavel {
                        Some((desde, antes)) if *antes == itens => {
                            // Parado há 5 s: é o normal (fora da prova).
                            if t.seconds() - desde >= 5.0 {
                                normal = Some(agora.clone());
                            }
                            // Parado há 8 s e falta peça guardada: veste.
                            // Só fora da cena da loja (sem cópia nossa por perto).
                            if t.seconds() - desde >= 3.0 && copias_perto == 0 {
                                for peca in guarda.pecas.clone() {
                                    if itens.contains(&peca.item) {
                                        continue;
                                    }
                                    let feitas = guarda.tentativas.iter().find(|(i, _)| *i == peca.item).map_or(0, |(_, n)| *n);
                                    if feitas >= 4 {
                                        continue;
                                    }
                                    guarda.tentativas.retain(|(i, _)| *i != peca.item);
                                    guarda.tentativas.push((peca.item, feitas + 1));
                                    let ok = vestir::vestir(j.base, p, ctx, peca.item, peca.cor);
                                    anotar(t, &format!("roupas: vestindo {:08x} (tentativa {}): {}", peca.item, feitas + 1, if ok { "pedido aceito" } else { "recusado" }));
                                    // Recusada 4 vezes: este corpo não veste isso (não é roupa dele).
                                    if !ok && feitas + 1 >= 4 {
                                        guarda.pecas.retain(|g| g.item != peca.item);
                                        guarda.gravar(t);
                                        anotar(t, &format!("roupas: {:08x} saiu da lista (o corpo não veste)", peca.item));
                                    }
                                }
                            }
                            // Corpo parado, fora da loja, com o que foi comprado: manda a lista
                            // inteira do corpo ao servidor (a seleção e os outros passam a ver).
                            let falta = guarda.pecas.iter().any(|g| {
                                !itens.contains(&g.item) && guarda.tentativas.iter().find(|(i, _)| *i == g.item).map_or(0, |(_, n)| *n) < 4
                            });
                            // LEONIDA 20/12 (0.11.4, plano 014): sem compra também manda, marcado com
                            // "00000000" na frente: o corpo como está, para o servidor guardar o de quem
                            // ainda não tem as peças guardadas (um visual pronto do jogo). O servidor só
                            // aceita esse se não tiver nada guardado e a pessoa não estiver de farda.
                            let compra = !guarda.pecas.is_empty() && !falta;
                            if t.seconds() - desde >= 6.0
                                && copias_perto == 0
                                && (compra || guarda.pecas.is_empty())
                                && t.seconds() - corpo_desde > 10.0
                                && t.seconds() >= enviar_em
                            {
                                let mut pecas: Vec<String> = agora
                                    .iter()
                                    .map(|g| match g.cor {
                                        Some(c) if c != vestir::BASE => format!("{:08x}:{c:08x}", g.item),
                                        _ => format!("{:08x}", g.item),
                                    })
                                    .collect();
                                if !compra {
                                    pecas.insert(0, "00000000".to_owned());
                                }
                                // A categoria de cada peça (a que o jogo diz), para o servidor saber o que
                                // é roupa e o que é corpo. Fora da assinatura: só classifica.
                                let categorias: String = agora
                                    .iter()
                                    .filter(|g| g.categoria != g.item)
                                    .map(|g| format!("{:08x}:{:08x}", g.item, g.categoria))
                                    .collect::<Vec<_>>()
                                    .join(",");
                                let texto = pecas.join(",");
                                if texto != enviado {
                                    enviado = texto;
                                    enviar_em = t.seconds() + 30.0;
                                    let pasta = t.data_dir();
                                    match (envio::chave(&pasta), envio::destino(&pasta)) {
                                        (Ok(chave), Some(destino)) => {
                                            anotar(t, &format!("visual: mandando {} peça(s) a {destino}", pecas.len()));
                                            let recados = achados_guid.clone();
                                            em_thread(move || {
                                                let r = envio::enviar(&destino, &chave, &pecas, &categorias);
                                                if let Ok(mut l) = recados.lock() {
                                                    l.push(match r {
                                                        Ok(resposta) => format!("visual: resposta: {resposta}"),
                                                        Err(e) => format!("visual: não chegou ({e})"),
                                                    });
                                                }
                                            });
                                        }
                                        (Err(e), _) => anotar(t, &format!("visual: sem chave ({e})")),
                                        (_, None) => anotar(t, "visual: sem endereço do servidor"),
                                    }
                                }
                            }
                        }
                        _ => estavel = Some((t.seconds(), itens)),
                    }
                    desenhado_agora = Some(agora);
                }
                None => desenhado_agora = None,
            }
        }
        if ligado && t.seconds() >= ler_em {
            ler_em = t.seconds() + 0.25;
            // A procura na memória toda demora: uma vez só (a tecla 9 pede outra).
            let jogo = Jogo::achar(!procurou);
            procurou = true;
            if let Ok(j) = jogo
                && !diagnosticado
            {
                diagnosticado = true;
                diagnostico(t, j.base);
            }
            let agora = match jogo {
                Ok(j) if game::player_ped(t).is_some() => Some(j.saldo()),
                Ok(_) => {
                    problema = "personagem ainda não está no mundo";
                    None
                }
                Err(porque) => {
                    if problema != porque {
                        anotar(t, &format!("sem leitura: {porque}"));
                    }
                    problema = porque;
                    None
                }
            };
            match (visto, agora) {
                (Some(antes), Some(novo)) if antes != novo => {
                    // A própria DLL acertando a carteira pelo servidor: não é compra.
                    let nosso = alvo.is_some_and(|(a, _)| a == novo.carteira);
                    if nosso {
                        alvo = None;
                    }
                    let pagou = novo.carteira < antes.carteira && !nosso;
                    // Gasto numa loja do jogo, no nosso personagem: o servidor desconta.
                    if pagou && !historia && !servidor_personagem.is_empty() {
                        let valor = antes.carteira - novo.carteira;
                        gastos.push((valor, envio::agora_ms()));
                        diferente_vezes = 0;
                        anotar(t, &format!("dinheiro: gastou {} no jogo; vai para o servidor descontar", dinheiro(valor)));
                    }
                    // Pagou na carteira: retrato do que está desenhado agora (a
                    // prova ainda no corpo). O que sumir dele quando a loja
                    // desfizer a prova é o que foi comprado.
                    if pagou {
                        pagou_em = t.seconds();
                    }
                    if pagou
                        && t.seconds() - corpo_desde > 10.0
                        && let Some(agora) = &desenhado_agora
                    {
                        if !copia_extras.is_empty() {
                            guarda.somar(&copia_extras);
                            guarda.gravar(t);
                            guarda.tentativas.clear();
                            estavel = None;
                            anotar(t, &format!("roupas: COMPRADO (cópia) {}; guardadas: {}", lista(&copia_extras), lista(&guarda.pecas)));
                        }
                        let inv = Jogo::achar(false).ok().zip(game::player_ped(t)).and_then(|(j, p)| vestir::inventario(j.base, p));
                        anotar(t, &format!("roupas: inventário no pagamento: {}", inv.as_ref().map_or("não lido".to_owned(), |i| format!("{} item(ns)", i.len()))));
                        if let Some(inv) = inv {
                            inv_pago = Some((inv, t.seconds(), 0));
                        }
                        anotar(t, &format!("roupas: pagou {}; retrato com {} peça(s)", dinheiro(antes.carteira - novo.carteira), agora.len()));
                    }
                    let texto = mudanca(antes, novo);
                    // LEONIDA 20/12: conta de teste; para o jogador fica só no log.
                    if cfg!(feature = "teste") {
                        t.notify(&texto, 6000);
                    }
                    anotar(t, &texto);
                }
                (None, Some(novo)) => {
                    anotar(
                        t,
                        &format!("saldo lido: carteira {} banco {} cofre {}", dinheiro(novo.carteira), dinheiro(novo.banco), dinheiro(novo.cofre)),
                    );
                    // Na primeira leitura, só olha se o banco tem onde guardar
                    // (nada é pedido ao jogo).
                    if !olhou_banco {
                        olhou_banco = true;
                        let (tem, texto) = olhar_banco();
                        tem_lugar = tem;
                        anotar(t, &format!("banco ao entrar: {}: {texto}", if tem { "TEM onde guardar" } else { "sem onde guardar" }));
                    }
                }
                _ => {}
            }
            visto = agora;
        }
        // Dinheiro ligado ao servidor: só no nosso personagem (corpo desenhado, não o
        // protagonista do save), com a carteira do jogo lida.
        let no_nosso = !historia && desenhado_agora.is_some() && t.seconds() - corpo_desde > 8.0;
        if let Some((pedido_em_s, r)) = resposta_saldo.try_lock().ok().and_then(|mut v| v.take()) {
            saldo_no_ar = false;
            let recado = match r {
                Ok(Some(s)) => {
                    // LEONIDA 20/12 (plano 013): o servidor mandou pôr estas armas na mão.
                    for arma in &s.armas {
                        anotar(t, &format!("armas: o servidor pediu {arma:08x}"));
                        fila_armas.uma(*arma);
                    }
                    if s.personagem != servidor_personagem {
                        anotar(t, &format!("dinheiro: servidor: {} com carteira {} e banco {}", s.personagem, dinheiro(s.carteira), dinheiro(s.banco)));
                        servidor_personagem = s.personagem.clone();
                        diferente_vezes = 0;
                    }
                    // Só acerta com tudo quieto: nenhum gasto a mandar, a caminho ou
                    // esperando o servidor, e uma resposta pedida depois do último gasto.
                    let quieto = s.pendentes == 0 && gastos.is_empty() && !gasto_no_ar && alvo.is_none() && pedido_em_s > gasto_confirmado_em;
                    if let (true, true, Some(g)) = (quieto, no_nosso, visto.as_ref().map(|v| v.carteira)) {
                        if g == s.carteira {
                            diferente_vezes = 0;
                        } else {
                            diferente_vezes += 1;
                            // Duas respostas seguidas diferentes: não é um gasto no meio do caminho.
                            if diferente_vezes >= 2 {
                                diferente_vezes = 0;
                                let feito = Jogo::achar(false).and_then(|j| {
                                    if s.carteira > g {
                                        j.somar(s.carteira - g).map(|()| s.carteira)
                                    } else if s.carteira > 0 {
                                        j.tirar(g - s.carteira).map(|()| s.carteira)
                                    } else if g > 1 {
                                        j.tirar(g - 1).map(|()| 1) // tirar tudo é outra função do jogo
                                    } else {
                                        Err("nada a tirar")
                                    }
                                });
                                match feito {
                                    Ok(fica) => {
                                        alvo = Some((fica, t.seconds() + 5.0));
                                        anotar(t, &format!("dinheiro: carteira do jogo {} -> {} (a do servidor)", dinheiro(g), dinheiro(fica)));
                                    }
                                    Err(e) => anotar(t, &format!("dinheiro: não acertou a carteira ({e})")),
                                }
                            }
                        }
                    }
                    String::new()
                }
                Ok(None) => {
                    servidor_personagem.clear();
                    "dinheiro: o servidor não tem personagem em jogo com esta chave".to_owned()
                }
                Err(e) => format!("dinheiro: saldo não chegou ({e})"),
            };
            if recado != dinheiro_recado {
                if !recado.is_empty() {
                    anotar(t, &recado);
                }
                dinheiro_recado = recado;
            }
        }
        if let Some((quando, r)) = resposta_gasto.try_lock().ok().and_then(|mut v| v.take()) {
            gasto_no_ar = false;
            match r {
                Ok(()) => {
                    gastos.retain(|(_, q)| *q != quando);
                    gasto_confirmado_em = t.seconds();
                    anotar(t, "dinheiro: gasto entregue ao servidor");
                }
                Err(e) => {
                    gasto_em = t.seconds() + 10.0;
                    anotar(t, &format!("dinheiro: gasto não entregue, tento de novo ({e})"));
                }
            }
        }
        if alvo.is_some_and(|(_, ate)| t.seconds() > ate) {
            alvo = None;
        }
        // LEONIDA 20/12 (plano 010): a cada 15 s, assinado, mesmo antes de escolher o
        // personagem: é na tela de entrada que o servidor confere se a DLL está aqui.
        if let Some(r) = presenca.try_lock().ok().and_then(|mut v| v.take()) {
            presenca_no_ar = false;
            let ok = r.is_ok();
            if presenca_antes != Some(ok) {
                presenca_antes = Some(ok);
                match r {
                    Ok(()) => anotar(t, &format!("presença: o servidor sabe que a DLL {} está aqui", env!("CARGO_PKG_VERSION"))),
                    Err(e) => anotar(t, &format!("presença: não chegou ({e})")),
                }
            }
        }
        if !presenca_no_ar && t.seconds() >= presenca_em {
            presenca_em = t.seconds() + 15.0;
            let pasta = t.data_dir();
            if let (Ok(chave), Some(destino)) = (envio::chave(&pasta), envio::destino(&pasta)) {
                presenca_no_ar = true;
                let volta = presenca.clone();
                em_thread(move || {
                    let r = envio::mandar_presenca(&destino, &chave);
                    if let Ok(mut v) = volta.lock() {
                        *v = Some(r);
                    }
                });
            }
        }
        if no_nosso && (!saldo_no_ar && t.seconds() >= saldo_em || !gasto_no_ar && !gastos.is_empty() && t.seconds() >= gasto_em) {
            let pasta = t.data_dir();
            if let (Ok(chave), Some(destino)) = (envio::chave(&pasta), envio::destino(&pasta)) {
                if !gasto_no_ar && t.seconds() >= gasto_em
                    && let Some(&(valor, quando)) = gastos.first()
                {
                    gasto_no_ar = true;
                    let (chave, destino, volta) = (envio::chave(&pasta), destino.clone(), resposta_gasto.clone());
                    em_thread(move || {
                        let r = chave.map_err(|e| e.to_owned()).and_then(|c| envio::mandar_gasto(&destino, &c, valor, quando));
                        if let Ok(mut v) = volta.lock() {
                            *v = Some((quando, r));
                        }
                    });
                }
                if !saldo_no_ar && t.seconds() >= saldo_em {
                    saldo_no_ar = true;
                    saldo_em = t.seconds() + 4.0;
                    let (volta, pedido_em_s) = (resposta_saldo.clone(), t.seconds());
                    em_thread(move || {
                        let r = envio::pedir_saldo(&destino, &chave);
                        if let Ok(mut v) = volta.lock() {
                            *v = Some((pedido_em_s, r));
                        }
                    });
                }
            }
        }
        // Pedido por arquivo (teste sem ninguém no teclado): `pedido.txt` na
        // pasta de dados do mod, com `olhar`, `abrir`, `banco N` ou
        // `carteira N`. Lido uma vez por segundo e apagado.
        if let Ok(mut linhas) = achados_guid.try_lock() {
            for linha in linhas.drain(..) {
                anotar(t, &linha);
            }
        }
        // Pedestres do jogo: só no nosso servidor, com o nosso personagem.
        let no_servidor = !historia && !servidor_personagem.is_empty();
        if lista_pedestres.is_none()
            && let Ok(j) = Jogo::achar(false)
        {
            let ok = pedestres::confere(j.base, &legivel);
            anotar(t, if ok { "pedestres: lista do jogo conferida" } else { "pedestres: lista do jogo NÃO confere, vai pelos anéis" });
            lista_pedestres = Some(ok.then_some(j.base));
        }
        for linha in limpeza.passo(t, t.seconds(), no_servidor, lista_pedestres.flatten(), &|antes| anotar(t, antes)) {
            anotar(t, &linha);
        }
        // Fardas (20/12): com os policiais do jogo desligados, a plataforma apaga em até 0,4 s
        // todo boneco do grupo COP. Vigiando, cada boneco a até 30 m sai desse grupo no
        // quadro em que aparece, e as peças dele são lidas uma vez por modelo.
        if fardas_ate > t.seconds()
            && let (Some(b), Some(eu)) = (lista_pedestres.flatten(), game::player_ped(t))
            && let Some(a) = game::coords(t, eu)
        {
            for g in vestir::bonecos(b).unwrap_or_default() {
                if g == eu {
                    continue;
                }
                let Some(c) = game::coords(t, g) else { continue };
                if ((c.x - a.x).powi(2) + (c.y - a.y).powi(2) + (c.z - a.z).powi(2)).sqrt() > 30.0 {
                    continue;
                }
                let grupo = t.call(larp_mod_api::natives::GET_PED_RELATIONSHIP_GROUP_HASH, &larp_mod_api::Args::new().guid(g)).map_or(0, |r| r.0[0] as u32);
                if grupo == 0xA49E_591C {
                    // CIVMALE: fica de pé, sem ser policial para a varredura.
                    t.call(larp_mod_api::natives::SET_PED_RELATIONSHIP_GROUP_HASH, &larp_mod_api::Args::new().guid(g).uint(0x02B8_FA80));
                    anotar(t, &format!("fardas: boneco {:016x}{:016x} saiu do grupo dos policiais", g.high, g.low));
                }
                let modelo = t.call(larp_mod_api::natives::GET_ENTITY_MODEL, &larp_mod_api::Args::new().guid(g)).map_or(0, |r| r.0[0]);
                if modelo == 0 || fardas_lidas.iter().any(|(m, _)| *m == modelo) {
                    continue;
                }
                if let Some((pecas, ctx)) = vestir::desenhado(b, g)
                    && pecas.len() >= 5
                {
                    anotar(t, &format!("fardas: lido {modelo:016x} (contexto {ctx:08x}), {} peça(s): {}", pecas.len(), lista(&pecas)));
                    fardas_lidas.push((modelo, pecas));
                }
            }
        }
        // Teste de armas: um passo por vez (plano 011).
        for linha in fila_armas.passo(t, t.seconds(), &|antes| anotar(t, antes)) {
            anotar(t, &linha);
        }
        let mut pedido = String::new();
        // Pedidos por arquivo: só na DLL de teste (plano 010).
        if cfg!(feature = "teste") && visto.is_some() && t.seconds() >= pedido_em {
            pedido_em = t.seconds() + 1.0;
            let arquivo = t.data_dir().join("pedido.txt");
            if let Ok(texto) = std::fs::read_to_string(&arquivo) {
                let _ = std::fs::remove_file(&arquivo);
                pedido = texto.trim().to_lowercase();
                anotar(t, &format!("pedido por arquivo: {pedido}"));
            }
        }
        if !pedido.is_empty() {
            let mut partes = pedido.split_whitespace();
            let o_que = partes.next().unwrap_or_default();
            let valor = partes.next().and_then(|v| v.parse::<i64>().ok()).unwrap_or(500);
            match o_que {
                "olhar" => {
                    let (tem, texto) = olhar_banco();
                    tem_lugar = tem;
                    anotar(t, &format!("banco: {texto}"));
                }
                "abrir" if abrindo.is_none() => abrindo = Some((0, 0.0)),
                "olharcaixa" | "porcaixa" => {
                    // A caixa de $15.000 pelos compartimentos do banco: cabe
                    // dentro da conta?
                    let so_olhar = o_que == "olharcaixa";
                    for (onde, nome) in [(BANCO, "banco"), (0x3CC9_BCDC, "banco 2")] {
                        let r = Jogo::achar(false).and_then(|j| j.guardar(CONTA_E_CAIXAS[1].0, onde, 1, so_olhar));
                        let texto = match &r {
                            Ok(v) => format!("coube={} lugares={} achados={} cabe {}", v.coube, v.lugares, v.achados, v.cabe),
                            Err(porque) => format!("erro ({porque})"),
                        };
                        anotar(t, &format!("{o_que} pelo {nome}: {texto}"));
                        if !so_olhar && r.is_ok() {
                            break;
                        }
                    }
                }
                "caminhos" => {
                    // Os caminhos de cada compartimento, inteiros. Só leitura.
                    if let Ok(j) = Jogo::achar(false) {
                        for (nome, hash) in COMPARTIMENTOS {
                            // SAFETY: a função do jogo conferida em `achar`.
                            let c = unsafe { std::mem::transmute::<usize, unsafe extern "C" fn(u32) -> usize>(j.base + COMPARTIMENTO_DE)(hash) };
                            let (Some(lista), true) = (ponteiro(c + 0x8), legivel(c, 0x20)) else {
                                anotar(t, &format!("caminhos {nome}: nada"));
                                continue;
                            };
                            // SAFETY: conferido legível acima.
                            let n = unsafe { ((c + 0x10) as *const u16).read_unaligned() } as usize;
                            anotar(t, &format!("caminhos {nome}: {n} @{lista:x}: {}", hex(lista, (n * 0x24).clamp(0x30, 0x200))));
                        }
                    }
                }
                "acharguid" => {
                    // `acharguid <32 hex>`: onde mais esses 16 bytes aparecem.
                    let texto = pedido.split_whitespace().nth(1).unwrap_or_default().to_owned();
                    let bytes: Vec<u8> = (0..texto.len() / 2).filter_map(|i| u8::from_str_radix(texto.get(i * 2..i * 2 + 2)?, 16).ok()).collect();
                    if let Ok(alvo) = <[u8; 16]>::try_from(bytes.as_slice()) {
                        let saida = std::sync::Arc::clone(&achados_guid);
                        em_thread(move || {
                            let antes = std::time::Instant::now();
                            let lista = procurar_bytes(alvo, 24);
                            let mut linhas = vec![format!("acharguid {texto}: {} achado(s) em {:.1} s", lista.len(), antes.elapsed().as_secs_f32())];
                            for (onde, volta) in lista {
                                let h = volta.chunks(4).map(|c| c.iter().map(|b| format!("{b:02x}")).collect::<String>()).collect::<Vec<_>>().join(" ");
                                linhas.push(format!("  @{onde:x} (-40..+40): {h}"));
                            }
                            if let Ok(mut s) = saida.lock() {
                                s.extend(linhas);
                            }
                        });
                    } else {
                        anotar(t, "acharguid: precisa de 32 dígitos hexadecimais");
                    }
                }
                "achar32" => {
                    // LEONIDA 20/12: `achar32 <8 hex> [<8 hex>...]`: onde esses valores de 32 bits
                    // aparecem na memória, com a vizinhança (a tabela de versões dos carros).
                    let alvos: Vec<u32> = pedido.split_whitespace().skip(1).filter_map(|h| u32::from_str_radix(h.trim_start_matches("0x"), 16).ok()).take(16).collect();
                    if alvos.is_empty() {
                        anotar(t, "achar32: diga os valores em hex");
                    } else {
                        let saida = std::sync::Arc::clone(&achados_guid);
                        em_thread(move || {
                            let antes = std::time::Instant::now();
                            let lista = procurar_u32(&alvos, 24);
                            let mut linhas = vec![format!("achar32: {} achado(s) em {:.1} s", lista.len(), antes.elapsed().as_secs_f32())];
                            for (v, onde, volta) in lista {
                                let h = volta.chunks(4).map(|c| c.iter().rev().map(|b| format!("{b:02x}")).collect::<String>()).collect::<Vec<_>>().join(" ");
                                linhas.push(format!("  {v:08x} @{onde:x} (-60..+a0, palavras de 32 bits): {h}"));
                            }
                            if let Ok(mut s) = saida.lock() {
                                s.extend(linhas);
                            }
                        });
                    }
                }
                "tabela" => {
                    // LEONIDA 20/12: `tabela <endereço hex do campo da versão de uma entrada> [passo]`:
                    // a tabela de versões (presets) dos carros do jogo, inteira, para `tabela.txt`.
                    // Cada entrada (144 bytes; 8 antes da versão fica a marca da classe): versão,
                    // etiqueta, kit, modelo (32 bits), e a lista de peças (itens de 32 bits).
                    let mut partes = pedido.split_whitespace().skip(1);
                    let base = partes.next().and_then(|h| usize::from_str_radix(h.trim_start_matches("0x"), 16).ok());
                    let passo = partes.next().and_then(|s| s.parse::<usize>().ok()).filter(|p| (64..=1024).contains(p)).unwrap_or(144);
                    if let Some(base) = base.filter(|b| *b > 0x1_0000) {
                        let arquivo = t.data_dir().join("tabela.txt");
                        let saida = std::sync::Arc::clone(&achados_guid);
                        em_thread(move || {
                            let recado = |s: String| {
                                if let Ok(mut l) = saida.lock() {
                                    l.push(s);
                                }
                            };
                            let mut marca = [0u8; 8];
                            if !copiar(base - 8, &mut marca) {
                                return recado("tabela: não deu para ler esse endereço".to_owned());
                            }
                            // Para trás, até a marca mudar: a primeira entrada.
                            let mut primeiro = base;
                            let mut voltas = 0usize;
                            loop {
                                let mut m = [0u8; 8];
                                if primeiro < passo + 0x1_0000 || voltas > 400_000 || !copiar(primeiro - passo - 8, &mut m) || m != marca {
                                    break;
                                }
                                primeiro -= passo;
                                voltas += 1;
                            }
                            let mut texto = String::new();
                            let mut quantos = 0usize;
                            let mut em = primeiro;
                            let mut e = vec![0u8; passo];
                            loop {
                                if quantos > 800_000 || !copiar(em - 8, &mut e) || e[..8] != marca {
                                    break;
                                }
                                let w = |o: usize| u32::from_le_bytes([e[8 + o], e[9 + o], e[10 + o], e[11 + o]]);
                                let q = |o: usize| u64::from_le_bytes([e[8 + o], e[9 + o], e[10 + o], e[11 + o], e[12 + o], e[13 + o], e[14 + o], e[15 + o]]) as usize;
                                let (versao, etiqueta, kit, modelo, n, lista) = (w(0), w(4), w(8), w(12), w(24) as usize, q(32));
                                let mut itens = String::new();
                                if n > 0 && n <= 512 && lista > 0x1_0000 {
                                    let mut b = vec![0u8; n * 4];
                                    if copiar(lista, &mut b) {
                                        itens = b.chunks(4).map(|c| format!("{:08x}", u32::from_le_bytes([c[0], c[1], c[2], c[3]]))).collect::<Vec<_>>().join(",");
                                    }
                                }
                                let resto = e[8 + 16..].chunks(4).map(|c| c.iter().rev().map(|x| format!("{x:02x}")).collect::<String>()).collect::<Vec<_>>().join(" ");
                                texto.push_str(&format!("{em:x} {versao:08x} {etiqueta:08x} {kit:08x} {modelo:08x} {n} [{itens}] | {resto}\n"));
                                em += passo;
                                quantos += 1;
                            }
                            let gravou = std::fs::write(&arquivo, texto).is_ok();
                            recado(format!("tabela: {quantos} entrada(s) a partir de {primeiro:x} ({voltas} antes da dada), {}", if gravou { "gravada em tabela.txt" } else { "NÃO gravada" }));
                        });
                    } else {
                        anotar(t, "tabela: diga o endereço em hex");
                    }
                }
                "armas_tipos" => {
                    // LEONIDA 20/12: lê `armas_lista.txt` (códigos em hex) e grava em `armas_tipos.txt`
                    // o que o jogo diz de cada arma (existe, tipo de munição, máximo).
                    let pasta = t.data_dir();
                    let lista: Vec<u32> = std::fs::read_to_string(pasta.join("armas_lista.txt"))
                        .unwrap_or_default()
                        .split_whitespace()
                        .filter_map(|h| u32::from_str_radix(h.trim_start_matches("0x"), 16).ok())
                        .take(400)
                        .collect();
                    let linhas = armas::tipos(t, &lista);
                    let gravou = std::fs::write(pasta.join("armas_tipos.txt"), linhas.join("\n")).is_ok();
                    anotar(t, &format!("armas_tipos: {} linha(s), {}", linhas.len(), if gravou { "gravado" } else { "NÃO gravado" }));
                }
                "ler" => {
                    // LEONIDA 20/12: `ler <endereço hex> [bytes hex]`: copia esse pedaço da memória do
                    // jogo para `mem_<endereço>.bin` (só leitura; página que não dá para ler fica zerada).
                    let mut partes = pedido.split_whitespace().skip(1);
                    let base = partes.next().and_then(|h| usize::from_str_radix(h.trim_start_matches("0x"), 16).ok());
                    let n = partes.next().and_then(|h| usize::from_str_radix(h.trim_start_matches("0x"), 16).ok()).unwrap_or(0x1000).clamp(0x10, 16 << 20);
                    match base.filter(|b| *b > 0x1_0000) {
                        Some(base) => {
                            let mut tudo = vec![0u8; n];
                            let (mut em, mut lidos) = (0usize, 0usize);
                            while em < n {
                                let passo = (n - em).min(0x1000 - ((base + em) & 0xfff));
                                if copiar(base + em, &mut tudo[em..em + passo]) {
                                    lidos += passo;
                                }
                                em += passo;
                            }
                            let gravou = std::fs::write(t.data_dir().join(format!("mem_{base:x}.bin")), &tudo).is_ok();
                            anotar(t, &format!("ler: {lidos:x} de {n:x} bytes a partir de {base:x}, {}", if gravou { "gravado" } else { "NÃO gravado" }));
                        }
                        None => anotar(t, "ler: diga o endereço em hex"),
                    }
                }
                "liberar" | "fechar" => {
                    // Deixa um script do jogo começar no modo livre (a regra do
                    // FasterMP lê esta variável a cada script que começa).
                    // `liberar 71bd9cf7,...`; `fechar` volta ao normal.
                    let lista = if o_que == "liberar" { pedido.split_whitespace().nth(1).unwrap_or_default().to_owned() } else { String::new() };
                    // SAFETY: só a thread do jogo mexe nesta variável.
                    unsafe { std::env::set_var("LARP_FREEMODE_ALLOW", &lista) };
                    // Guardada para valer desde a próxima abertura do jogo, antes
                    // de o modo livre encerrar os scripts da história.
                    let arquivo = t.data_dir().join("liberar.txt");
                    let _ = if lista.is_empty() { std::fs::remove_file(&arquivo) } else { std::fs::write(&arquivo, &lista) };
                    anotar(t, &format!("scripts liberados no modo livre: [{lista}] (agora e nas próximas aberturas)"));
                }
                "avisar" => match Jogo::achar(false) {
                    Ok(j) => {
                        j.avisar();
                        anotar(t, "saldos avisados ao jogo (HUD e telas)");
                    }
                    Err(porque) => anotar(t, &format!("avisar: {porque}")),
                },
                "dar" => {
                    // `dar <hash hex>`: um item da lista da conta, um só.
                    let item = pedido.split_whitespace().nth(1).and_then(|h| u32::from_str_radix(h.trim_start_matches("0x"), 16).ok());
                    match item.filter(|i| CONTA_E_CAIXAS.iter().any(|(c, _)| c == i)) {
                        Some(item) => {
                            let texto = match Jogo::achar(false).and_then(|j| j.dar(item, 1)) {
                                Ok(()) => "pedido aceito".to_owned(),
                                Err(porque) => format!("recusado ({porque})"),
                            };
                            anotar(t, &format!("dar {item:08x}: {texto}"));
                        }
                        None => anotar(t, "dar: só itens da conta do banco"),
                    }
                }
                "olharem" | "guardarem" => {
                    // `olharem <compartimento hex> [valor]`: onde cabe dinheiro
                    // nesse compartimento; `guardarem` também guarda.
                    let mut p = pedido.split_whitespace().skip(1);
                    let onde = p.next().and_then(|h| u32::from_str_radix(h.trim_start_matches("0x"), 16).ok());
                    let quanto = p.next().and_then(|v| v.parse::<i64>().ok()).unwrap_or(1).clamp(1, MAXIMO as i64);
                    match onde.filter(|o| COMPARTIMENTOS.iter().any(|(_, h)| h == o)) {
                        Some(onde) => {
                            let r = Jogo::achar(false).and_then(|j| j.guardar(DINHEIRO, onde, quanto, o_que == "olharem"));
                            let texto = match &r {
                                Ok(v) => format!("coube={} lugares={} achados={} cabe {}", v.coube, v.lugares, v.achados, dinheiro(v.cabe)),
                                Err(porque) => format!("erro ({porque})"),
                            };
                            anotar(t, &format!("{o_que} {onde:08x} {}: {texto}", dinheiro(quanto)));
                        }
                        None => anotar(t, "olharem: só compartimentos conhecidos"),
                    }
                }
                "roupas" => {
                    anotar(t, &format!("roupas: desenhado {}", desenhado_agora.as_deref().map_or("?".to_owned(), lista)));
                    anotar(t, &format!("roupas: normal {}", normal.as_deref().map_or("?".to_owned(), lista)));
                    anotar(t, &format!("roupas: guardadas {}", lista(&guarda.pecas)));
                }
                "inventario" => {
                    let inv = Jogo::achar(false).ok().zip(game::player_ped(t)).and_then(|(j, p)| vestir::inventario(j.base, p));
                    match inv {
                        Some(itens) => {
                            anotar(t, &format!("inventário: {} item(ns)", itens.len()));
                            for c in itens.chunks(12) {
                                let linha: Vec<String> = c.iter().map(|g| format!("{:08x}@{:08x}{}", g.item, g.lugar, if g.vestido { "*" } else { "" })).collect();
                                anotar(t, &format!("inventário: {}", linha.join(" ")));
                            }
                        }
                        None => anotar(t, "inventário: não lido"),
                    }
                }
                "vestir" => {
                    let item = pedido.split_whitespace().nth(1).and_then(|h| u32::from_str_radix(h.trim_start_matches("0x"), 16).ok());
                    let feito = Jogo::achar(false).ok().zip(game::player_ped(t)).zip(item).map(|((j, p), item)| {
                        let ctx = vestir::desenhado(j.base, p).map_or(0, |d| d.1);
                        let cor = vestir::cor_normal(j.base, ctx, item);
                        (item, cor, vestir::vestir(j.base, p, ctx, item, cor))
                    });
                    match feito {
                        Some((item, cor, ok)) => anotar(t, &format!("vestir {item:08x} (cor {}): {}", cor.map_or("-".to_owned(), |c| format!("{c:08x}")), if ok { "pedido aceito" } else { "recusado" })),
                        None => anotar(t, "vestir: diga a peça em hex"),
                    }
                }
                // `fardas`: as peças (item/cor/categoria) do próprio personagem e de cada
                // boneco a até 15 m, com o modelo dele: para vestir a farda do jogo (20/12).
                "fardas" => {
                    match Jogo::achar(false).ok().zip(game::player_ped(t)) {
                        Some((j, eu)) => {
                            match vestir::desenhado(j.base, eu) {
                                Some((pecas, ctx)) => anotar(t, &format!("fardas: eu (contexto {ctx:08x}), {} peça(s): {}", pecas.len(), lista(&pecas))),
                                None => anotar(t, "fardas: eu: não lido"),
                            }
                            let aqui = game::coords(t, eu);
                            let mut vistos = 0;
                            let todos_bonecos = vestir::bonecos(j.base);
                            let mut mais_perto = f32::MAX;
                            for g in todos_bonecos.iter().flatten() {
                                if let (Some(a), Some(c)) = (aqui, game::coords(t, *g)) {
                                    if *g != eu {
                                        mais_perto = mais_perto.min(((c.x - a.x).powi(2) + (c.y - a.y).powi(2) + (c.z - a.z).powi(2)).sqrt());
                                    }
                                }
                            }
                            anotar(t, &format!("fardas: {} boneco(s) no jogo; o mais perto a {:.1} m", todos_bonecos.as_ref().map_or(0, |v| v.len()), mais_perto));
                            for g in todos_bonecos.unwrap_or_default() {
                                if g == eu || vistos >= 12 {
                                    continue;
                                }
                                let (Some(a), Some(c)) = (aqui, game::coords(t, g)) else { continue };
                                let d = ((c.x - a.x).powi(2) + (c.y - a.y).powi(2) + (c.z - a.z).powi(2)).sqrt();
                                if d > 15.0 {
                                    continue;
                                }
                                vistos += 1;
                                let modelo = t.call(larp_mod_api::natives::GET_ENTITY_MODEL, &larp_mod_api::Args::new().guid(g)).map_or(0, |r| r.0[0]);
                                match vestir::desenhado(j.base, g) {
                                    Some((pecas, ctx)) => anotar(t, &format!("fardas: boneco {modelo:016x} a {d:.1} m (contexto {ctx:08x}), {} peça(s): {}", pecas.len(), lista(&pecas))),
                                    None => anotar(t, &format!("fardas: boneco {modelo:016x} a {d:.1} m: não lido")),
                                }
                            }
                            anotar(t, &format!("fardas: {vistos} boneco(s) lido(s)"));
                        }
                        None => anotar(t, "fardas: sem jogo ou sem personagem"),
                    }
                }
                // `fardas_vigiar [s]`: vigia os bonecos perto por s segundos (60).
                "fardas_vigiar" => {
                    let s = pedido.split_whitespace().nth(1).and_then(|v| v.parse::<f64>().ok()).unwrap_or(60.0).clamp(5.0, 600.0);
                    fardas_ate = t.seconds() + s;
                    fardas_lidas.clear();
                    anotar(t, &format!("fardas: vigiando os bonecos a até 30 m por {s:.0} s"));
                }
                // `vestir_lista item[:cor] ...`: veste várias peças no próprio personagem.
                "vestir_lista" => {
                    match Jogo::achar(false).ok().zip(game::player_ped(t)) {
                        Some((j, p)) => {
                            let ctx = vestir::desenhado(j.base, p).map_or(0, |d| d.1);
                            let (mut aceitas, mut recusadas) = (Vec::new(), Vec::new());
                            for parte in pedido.split_whitespace().skip(1).take(64) {
                                let mut lados = parte.split(':');
                                let item = lados.next().and_then(|h| u32::from_str_radix(h, 16).ok());
                                let cor = lados.next().and_then(|h| u32::from_str_radix(h, 16).ok());
                                let Some(item) = item else { continue };
                                let cor = cor.or_else(|| vestir::cor_normal(j.base, ctx, item));
                                if vestir::vestir(j.base, p, ctx, item, cor) { aceitas.push(format!("{item:08x}")) } else { recusadas.push(format!("{item:08x}")) }
                            }
                            anotar(t, &format!("vestir_lista: {} aceita(s) [{}], {} recusada(s) [{}]", aceitas.len(), aceitas.join(" "), recusadas.len(), recusadas.join(" ")));
                        }
                        None => anotar(t, "vestir_lista: sem jogo ou sem personagem"),
                    }
                }
                "armas_teste" => {
                    fila_armas.todas();
                    anotar(t, &format!("armas: teste de {} armas começando", armas::TESTE.len()));
                }
                "arma" => match pedido.split_whitespace().nth(1).and_then(|h| u32::from_str_radix(h.trim_start_matches("0x"), 16).ok()) {
                    Some(h) => fila_armas.uma(h),
                    None => anotar(t, "arma: diga a arma em hex"),
                },
                "pedestres_off" => {
                    limpeza.desligada = true;
                    anotar(t, "pedestres: desligada a pedido");
                }
                "pedestres_ver" => {
                    limpeza.ver = true;
                    // `pedestres_ver 600`: anota sozinho por tantos segundos.
                    if let Some(s) = pedido.split_whitespace().nth(1).and_then(|s| s.parse::<f64>().ok()) {
                        limpeza.ver_ate = t.seconds() + s.min(3600.0);
                    }
                }
                "pedestres_on" => {
                    limpeza.desligada = false;
                    anotar(t, "pedestres: ligada a pedido");
                }
                "armas_tirar" => {
                    for linha in fila_armas.tirar_todas(t) {
                        anotar(t, &linha);
                    }
                }
                "esquecer" => {
                    guarda.pecas.clear();
                    guarda.gravar(t);
                    anotar(t, "roupas: guardadas apagadas");
                }
                "contar" => {
                    // Cru, para ver o que as nativas de inventário respondem.
                    let personagem = game::player_ped(t);
                    let inv_guid = personagem.and_then(|p| t.call(INVENTARIO_DO_PERSONAGEM, &larp_mod_api::Args::new().guid(p)));
                    anotar(t, &format!("contar: personagem {personagem:?}, inventário {:?}", inv_guid.map(|r| r.int())));
                    if let Some(inv) = inv_guid.map(|r| r.int()) {
                        for (item, nome) in [(DINHEIRO, "dinheiro")].into_iter().chain(CONTA_E_CAIXAS) {
                            let n = |todos: bool| {
                                t.call(QUANTIDADE_DO_ITEM, &larp_mod_api::Args::new().int(inv).hash(item).bool(todos)).map(|r| r.int())
                            };
                            anotar(t, &format!("contar: {nome}: {:?} / com filhos {:?}", n(false), n(true)));
                        }
                    }
                }
                "banco" | "carteira" => {
                    let banco = o_que == "banco";
                    let feito = Jogo::achar(false)
                        .and_then(|j| if banco { j.somar_no_banco(valor).map(Some) } else { j.somar(valor).map(|()| None) });
                    match feito {
                        Ok(lugares) => anotar(
                            t,
                            &format!("pedido aceito: +{} no {o_que}{}", dinheiro(valor), lugares.map_or(String::new(), |n| format!(" ({n} lugar(es))"))),
                        ),
                        Err(porque) => anotar(t, &format!("pedido recusado ({o_que}): {porque}")),
                    }
                }
                "blips" => {
                    // Os ícones do mapa do jogo com x, y e z, em `blips.tsv`
                    // na pasta de dados do mod. Só leitura.
                    let lidos = Jogo::achar(false).map_err(|porque| porque.to_owned()).and_then(|j| blips::listar(j.base));
                    match lidos {
                        Ok((texto, quantos)) => {
                            let arquivo = t.data_dir().join("blips.tsv");
                            match std::fs::write(&arquivo, texto) {
                                Ok(()) => anotar(t, &format!("blips: {quantos} ícones em {}", arquivo.display())),
                                Err(porque) => anotar(t, &format!("blips: não gravou ({porque})")),
                            }
                        }
                        Err(porque) => anotar(t, &format!("blips: {porque}")),
                    }
                }
                _ => anotar(t, "pedido desconhecido"),
            }
        }
        if !aberto {
            return;
        }
        if visto.is_some() {
            for (tecla, valor, banco) in ACOES {
                if !t.key_pressed(vk::key(tecla)) {
                    continue;
                }
                let onde = if banco { "no banco" } else { "na carteira" };
                let feito = Jogo::achar(false).and_then(|j| if banco { j.somar_no_banco(valor).map(Some) } else { j.somar(valor).map(|()| None) });
                recado = Some(match feito {
                    Ok(lugares) => {
                        let extra = lugares.map_or(String::new(), |n| format!(" ({n} lugar(es) do banco)"));
                        anotar(t, &format!("pedido aceito: +{} {onde}{extra}", dinheiro(valor)));
                        (format!("Pedido de {} {onde} aceito pelo jogo", dinheiro(valor)), Tone::Good, t.seconds() + 6.0)
                    }
                    Err(porque) => {
                        anotar(t, &format!("pedido recusado ({onde}): {porque}"));
                        (porque.to_owned(), Tone::Warn, t.seconds() + 8.0)
                    }
                });
            }
            if t.key_pressed(vk::key('6')) && abrindo.is_none() {
                abrindo = Some((0, 0.0));
                recado = Some(("Abrindo a conta do banco...".to_owned(), Tone::Text, t.seconds() + 6.0));
            }
            if t.key_pressed(vk::key('5')) {
                recado = Some(match Jogo::achar(false).and_then(|j| j.tirar(100)) {
                    Ok(()) => {
                        anotar(t, "pedido aceito: -$100 da carteira");
                        ("Retirada de $100 aceita pelo jogo".to_owned(), Tone::Good, t.seconds() + 6.0)
                    }
                    Err(porque) => {
                        anotar(t, &format!("retirada recusada: {porque}"));
                        (porque.to_owned(), Tone::Warn, t.seconds() + 8.0)
                    }
                });
            }
        } else if t.key_pressed(vk::key('9')) {
            procurou = false;
        }
        let mut p = Panel::new(56);
        p.title(concat!("Dinheiro do jogo (teste ", env!("CARGO_PKG_VERSION"), ")"));
        match visto {
            Some(s) => {
                p.pair("Carteira", dinheiro(s.carteira), Tone::Value);
                p.pair("Banco", dinheiro(s.banco), Tone::Value);
                p.pair("Cofre", dinheiro(s.cofre), Tone::Value);
                p.rule();
                for (tecla, valor, banco) in ACOES {
                    p.pair(format!("Tecla {tecla}"), format!("+{} {}", dinheiro(valor), if banco { "no banco" } else { "na carteira" }), Tone::Text);
                }
                p.pair("Tecla 5", "-$100 da carteira", Tone::Text);
                p.pair("Tecla 6", "abrir a conta do banco", Tone::Text);
            }
            None => {
                p.pair("Saldo", "sem leitura", Tone::Warn);
                p.pair("Motivo", problema, Tone::Dim);
                p.pair("Tecla 9", "procurar o jogo de novo", Tone::Text);
            }
        }
        p.rule();
        p.pair("Tecla F7", "fecha", Tone::Dim);
        if let Some((texto, tom, ate)) = &recado
            && t.seconds() < *ate
        {
            p.text(texto.clone(), *tom);
        }
        t.show_panel(Surface::Menu, &p);
    });
    // Trocado por uma versão nova, ou tirado: o jogo volta a receber as teclas.
    let u = m.clone();
    m.on_unload(move || {
        u.capture_input(false);
        u.hide_panel(Surface::Menu);
    });
}
