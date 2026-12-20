//! LEONIDA 19/12: rua sem pedestres do jogo. O servidor tem `ambient = false`: a
//! plataforma zera em todo quadro a vontade do jogo de criar gente e carro, e
//! apaga os carros do jogo perto do jogador ("traffic: cleared" no log dela).
//! Pedestres ela não apaga, e o jogo cria alguns mesmo com a densidade em zero.
//! Aqui a DLL faz com eles o que a plataforma faz com os carros.
//!
//! Como acha: o pedestre mais perto de vários pontos em anéis à volta do jogador
//! (`GET_CLOSEST_PED`), virando um pouco a cada volta, como a plataforma faz.
//! NÃO `GET_PED_NEARBY_PEDS`: segundo a plataforma, a lista que ele cria estraga
//! a memória de scripts do jogo e derrubava o jogo (08/12).
//!
//! Quem apaga: só gente comum da rua. Tipo de população do jogo de 1 a 6 (a
//! multidão lê 4 ou 6; o jogador 7; o que um script criou 8: as cópias dos outros
//! jogadores, os nossos atendentes, os bonecos de provador), que nenhum script
//! marcou como seu (missão), que não é jogador e não está em carro (os carros, e
//! quem está neles, a plataforma já tira).
//!
//! Como apaga, como a plataforma: primeiro esconde, tira a colisão e congela; o
//! apagar de fato vem 2 s depois, poucos por vez, e nunca duas vezes o mesmo
//! (pedir de novo o apagar de alguém que o jogo ainda está desmontando derruba
//! o jogo).

use larp_mod_api::{Args, Guid, Mod, Vector3, game, natives as n};

// A lista de todos os pedestres que o jogo tem, lida da memória dele: a busca por
// lugar (`GET_CLOSEST_PED`) deixa a maior parte da multidão de fora (visto no jogo
// em 19/12: rua cheia, nenhum achado). Endereços e método iguais aos da plataforma
// (`mods/sixm/src/pool.rs`, GPL-3.0, como esta DLL), deste build do jogo; usados só
// se o código do jogo nesses lugares é o esperado.
const TRAVAR: (usize, [u8; 8]) = (0x4B40, [0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53]);
const DESTRAVAR: (usize, [u8; 8]) = (0x4D9_DAB0, [0x48, 0x8B, 0x01, 0xFF, 0x49, 0x10, 0x75, 0x2A]);
/// `(objeto, guid de saída, 2)`: o guid de script de uma entidade.
const GUID_DE: (usize, [u8; 8]) = (0x1FB_BAC0, [0x56, 0x57, 0x53, 0x48, 0x83, 0xEC, 0x20, 0xC5]);
const TRAVA_DAS_NATIVAS: usize = 0xAAD_44E0;
const LISTAS: usize = 0xABB_E7C0;
const DE_PEDESTRES: usize = 3;
const NO_MAXIMO: usize = 4096;
/// Só olha quem está até aqui (m).
const ALCANCE: f32 = 120.0;

/// Se o código do jogo nos três lugares é o esperado. `legivel(em, tamanho)`.
pub fn confere(base: usize, legivel: &dyn Fn(usize, usize) -> bool) -> bool {
    [TRAVAR, DESTRAVAR, GUID_DE].iter().all(|(em, bytes)| {
        legivel(base + em, bytes.len())
            // SAFETY: os bytes podem ser lidos (conferido na linha acima).
            && unsafe { std::slice::from_raw_parts((base + em) as *const u8, bytes.len()) } == bytes
    }) && legivel(base + LISTAS, 8 * 4) && legivel(base + TRAVA_DAS_NATIVAS, 8)
}

/// Todos os pedestres que o jogo tem. Só num tick, com `base` já conferida.
fn todos(base: usize) -> Vec<Guid> {
    let mut achados = Vec::new();
    // SAFETY: o código nos três lugares é o deste build (`confere`); a lista é lida
    // sob a trava que as nativas usam, e com limite.
    unsafe {
        let travar: extern "system" fn(usize) = std::mem::transmute(base + TRAVAR.0);
        let destravar: extern "system" fn(usize) = std::mem::transmute(base + DESTRAVAR.0);
        let guid_de: extern "system" fn(usize, *mut u64, u32) = std::mem::transmute(base + GUID_DE.0);
        travar(base + TRAVA_DAS_NATIVAS);
        let lista = *((base + LISTAS + DE_PEDESTRES * 8) as *const usize);
        if lista != 0 {
            let itens = *(lista as *const usize);
            let tamanho = *((lista + 8) as *const u32) as usize;
            let cabem = (*((lista + 12) as *const u32) as usize).min(NO_MAXIMO);
            let marcas = *((lista + 40) as *const *const u32);
            let mascara = *((lista + 48) as *const u32);
            if itens != 0 && tamanho > 0 && !marcas.is_null() && mascara != 0 {
                for i in 0..cabem {
                    if *marcas.add(i) & mascara != mascara {
                        continue;
                    }
                    let mut guid = [0u64; 2];
                    guid_de(itens + i * tamanho, guid.as_mut_ptr(), 2);
                    let g = Guid { low: guid[0], high: guid[1] };
                    if g.is_some() {
                        achados.push(g);
                    }
                }
            }
        }
        destravar(base + TRAVA_DAS_NATIVAS);
    }
    achados
}

/// (distância do anel, pontos nele, até onde cada ponto olha), em metros.
const ANEIS: [(f32, u8, f32); 5] = [(0.0, 1, 10.0), (12.0, 6, 9.0), (26.0, 9, 11.0), (44.0, 12, 13.0), (66.0, 14, 16.0)];
/// Uma volta nos anéis a cada tanto (s).
const VOLTA_A_CADA: f64 = 1.0;
/// Escondidos esperam isto antes do apagar (s).
const ESPERA: f64 = 2.0;
/// No máximo, por volta: escondidos novos e apagados.
const ESCONDER_MAX: usize = 8;
const APAGAR_MAX: usize = 4;
/// Um pedido de apagar não se repete antes disto (s).
const DE_NOVO: f64 = 15.0;
/// Os primeiros apagados vão um a um ao log; depois, um resumo a cada tanto.
const UM_A_UM: u32 = 20;
const RESUMO_A_CADA: f64 = 60.0;

#[derive(Default)]
pub struct Limpeza {
    pub desligada: bool,
    proxima: f64,
    volta: u32,
    /// Escondidos, esperando o apagar: quem e desde quando.
    escondidos: Vec<(Guid, f64)>,
    /// Apagar já pedido: quem e quando (não pedir de novo antes de `DE_NOVO`).
    pedidos: Vec<(Guid, f64)>,
    total: u32,
    no_periodo: u32,
    tipos: [u32; 7],
    resumo_em: f64,
    rodando: bool,
    /// Na próxima volta, anotar quem cada ponto achou e por que ficou.
    pub ver: bool,
    /// Até quando anotar sozinho, uma volta a cada 5.
    pub ver_ate: f64,
}

fn existe(m: &Mod, g: Guid) -> bool {
    m.call(n::DOES_ENTITY_EXIST, &Args::new().guid(g)).is_some_and(|r| r.bool())
}

fn sim(m: &Mod, nativa: u64, g: Guid) -> bool {
    m.call(nativa, &Args::new().guid(g)).is_some_and(|r| r.bool())
}

/// Para o diagnóstico: tudo o que decide.
fn ficha(m: &Mod, g: Guid, eu: Guid, aqui: Vector3) -> String {
    let tipo = m.call(n::GET_ENTITY_POPULATION_TYPE, &Args::new().guid(g)).map(|r| r.int());
    let longe = game::coords(m, g).map_or(-1.0, |c| ((c.x - aqui.x).powi(2) + (c.y - aqui.y).powi(2) + (c.z - aqui.z).powi(2)).sqrt());
    format!(
        "{:016x}{:016x} {longe:.0}m tipo={tipo:?} eu={} existe={} jogador={} missao={} carro={:?} visivel={}",
        g.high, g.low, g == eu, existe(m, g), sim(m, n::IS_PED_A_PLAYER, g), sim(m, n::IS_ENTITY_A_MISSION_ENTITY, g),
        game::in_any_vehicle(m, g), sim(m, n::IS_ENTITY_VISIBLE, g)
    )
}

/// O tipo de população, se for gente comum da rua (1 a 6).
fn da_rua(m: &Mod, g: Guid, eu: Guid) -> Option<i32> {
    if g == eu || !existe(m, g) {
        return None;
    }
    let tipo = m.call(n::GET_ENTITY_POPULATION_TYPE, &Args::new().guid(g)).map(|r| r.int())?;
    if !(1..=6).contains(&tipo) {
        return None;
    }
    if sim(m, n::IS_PED_A_PLAYER, g) || sim(m, n::IS_ENTITY_A_MISSION_ENTITY, g) {
        return None;
    }
    // Sem saber se está num carro, deixa (quem está em carro é da plataforma).
    if game::in_any_vehicle(m, g).unwrap_or(true) {
        return None;
    }
    Some(tipo)
}

fn mais_perto(m: &Mod, em: Vector3, raio: f32) -> Option<Guid> {
    let mut achado = Guid::NONE;
    let ok = m
        .call(n::GET_CLOSEST_PED, &Args::new().vector(em).float(raio).bool(true).bool(true).ptr(&raw mut achado).int(0).int(0).int(0).int(0))?
        .bool();
    (ok && achado.is_some()).then_some(achado)
}

fn esconder(m: &Mod, g: Guid) {
    m.call(n::SET_ENTITY_AS_MISSION_ENTITY, &Args::new().guid(g).bool(true).bool(true));
    m.call(n::SET_ENTITY_VISIBLE, &Args::new().guid(g).bool(false).bool(false));
    m.call(n::SET_ENTITY_COLLISION, &Args::new().guid(g).bool(false).bool(false));
    m.call(n::FREEZE_ENTITY_POSITION, &Args::new().guid(g).bool(true));
}

impl Limpeza {
    /// Uma volta, quando é hora. `pode`: no nosso servidor, com o nosso personagem.
    /// Devolve o que anotar; `antes` anota antes de cada chamada que apaga.
    pub fn passo(&mut self, m: &Mod, agora: f64, pode: bool, base: Option<usize>, antes: &dyn Fn(&str)) -> Vec<String> {
        let mut linhas = Vec::new();
        let roda = pode && !self.desligada;
        if roda != self.rodando {
            self.rodando = roda;
            linhas.push(if roda { "pedestres: limpeza ligada" } else { "pedestres: limpeza parada" }.to_owned());
            self.resumo_em = agora + RESUMO_A_CADA;
        }
        if !roda || agora < self.proxima {
            return linhas;
        }
        self.proxima = agora + VOLTA_A_CADA;
        let Some(eu) = game::player_ped(m) else { return linhas };
        let Some(aqui) = game::coords(m, eu) else { return linhas };
        self.pedidos.retain(|(_, quando)| agora - quando < DE_NOVO);

        // Apagar os que já esperaram.
        let mut apagados = 0;
        let mut fica = Vec::new();
        for (g, desde) in std::mem::take(&mut self.escondidos) {
            if agora - desde < ESPERA || apagados >= APAGAR_MAX {
                fica.push((g, desde));
                continue;
            }
            if self.pedidos.iter().any(|(p, _)| *p == g) {
                continue;
            }
            if !existe(m, g) {
                continue;
            }
            if self.total < UM_A_UM {
                antes(&format!("pedestres: apagando {:016x}{:016x}", g.high, g.low));
            }
            let mut var = g;
            m.call(n::DELETE_PED, &Args::new().ptr(&raw mut var));
            self.pedidos.push((g, agora));
            apagados += 1;
            self.total += 1;
            self.no_periodo += 1;
        }
        self.escondidos = fica;

        // Achar e esconder os novos.
        let ver = std::mem::take(&mut self.ver) || (agora < self.ver_ate && self.volta % 5 == 0);
        let mut pontos_vazios = 0u32;
        let giro = (self.volta % 16) as f32 / 16.0;
        self.volta = self.volta.wrapping_add(1);
        let mut vistos: Vec<Guid> = Vec::new();
        // Pela lista do jogo, os mais perto primeiro; sem ela, pelos anéis.
        let mut lista: Option<Vec<(f32, Guid)>> = base.map(|b| {
            let mut perto: Vec<(f32, Guid)> = todos(b)
                .into_iter()
                .filter(|g| *g != eu)
                .filter_map(|g| {
                    let c = game::coords(m, g)?;
                    let d = ((c.x - aqui.x).powi(2) + (c.y - aqui.y).powi(2) + (c.z - aqui.z).powi(2)).sqrt();
                    (d < ALCANCE).then_some((d, g))
                })
                .collect();
            perto.sort_by(|a, b| a.0.total_cmp(&b.0));
            perto
        });
        let mut da_lista = 0usize;
        if let Some(perto) = lista.take() {
            da_lista = perto.len();
            for (d, g) in perto {
                if ver && vistos.len() < 30 {
                    linhas.push(format!("pedestres ver: lista {d:.0}m: {}", ficha(m, g, eu, aqui)));
                }
                vistos.push(g);
                if self.escondidos.iter().any(|(e, _)| *e == g) || self.pedidos.iter().any(|(p, _)| *p == g) {
                    continue;
                }
                if self.escondidos.iter().filter(|(_, q)| *q == agora).count() >= ESCONDER_MAX {
                    break;
                }
                let Some(tipo) = da_rua(m, g, eu) else { continue };
                esconder(m, g);
                self.escondidos.push((g, agora));
                self.tipos[tipo as usize] += 1;
            }
        }
        for (distancia, pontos, alcance) in if base.is_some() { &ANEIS[..0] } else { &ANEIS[..] } {
            let (distancia, pontos, alcance) = (*distancia, *pontos, *alcance);
            for i in 0..pontos {
                if self.escondidos.len() >= 64 {
                    break;
                }
                let angulo = (f32::from(i) + giro) / f32::from(pontos) * std::f32::consts::TAU;
                let em = Vector3::new(aqui.x + distancia * angulo.cos(), aqui.y + distancia * angulo.sin(), aqui.z);
                let Some(g) = mais_perto(m, em, alcance) else {
                    pontos_vazios += 1;
                    continue;
                };
                if ver && !vistos.contains(&g) && vistos.len() < 30 {
                    linhas.push(format!("pedestres ver: anel {distancia:.0}m ponto {i}: {}", ficha(m, g, eu, aqui)));
                }
                if vistos.contains(&g) || self.escondidos.iter().any(|(e, _)| *e == g) || self.pedidos.iter().any(|(p, _)| *p == g) {
                    continue;
                }
                vistos.push(g);
                if vistos.len() > ESCONDER_MAX * 4 {
                    break;
                }
                let Some(tipo) = da_rua(m, g, eu) else { continue };
                if self.escondidos.iter().filter(|(_, d)| *d == agora).count() >= ESCONDER_MAX {
                    break;
                }
                esconder(m, g);
                self.escondidos.push((g, agora));
                self.tipos[tipo as usize] += 1;
            }
        }

        if ver {
            linhas.push(format!(
                "pedestres ver: {} achados ({}), {da_lista} na lista até {ALCANCE:.0} m, {pontos_vazios} pontos sem ninguém, {} escondidos esperando, {} apagados desde o começo",
                vistos.len(), if base.is_some() { "lista do jogo" } else { "anéis" }, self.escondidos.len(), self.total
            ));
        }
        if agora >= self.resumo_em {
            self.resumo_em = agora + RESUMO_A_CADA;
            if self.no_periodo > 0 {
                let tipos: Vec<String> = self.tipos.iter().enumerate().filter(|(_, n)| **n > 0).map(|(t, n)| format!("{t}:{n}")).collect();
                linhas.push(format!("pedestres: {} apagados no último minuto, {} desde o começo (tipos {})", self.no_periodo, self.total, tipos.join(" ")));
                self.no_periodo = 0;
            }
        }
        linhas
    }
}
