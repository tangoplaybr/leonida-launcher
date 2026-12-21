# Launcher Leonida RP

O launcher e o programa do **Leonida RP Brasil**, servidor de roleplay em português no GTA VI
(multiplayer FasterMP). Servidor de comunidade, sem ligação com a Rockstar Games ou a Take-Two.

**Para jogar:** baixe `Launcher-Leonida-RP.zip` na [página de releases](https://github.com/tangoplaybr/leonida-launcher/releases/latest),
extraia e abra o `Launcher Leonida RP.exe`. Passo a passo no `LEIA-ME.txt` do zip e em leonidarp.com.br.

## O que tem aqui

- `launcher/`: o Launcher Leonida RP. É uma cópia do launcher do [FasterMP](https://github.com/traidy2222/FasterMP)
  (`apps/sixm-launcher`), em português, que além do FasterMP instala e atualiza o programa do Leonida RP.
  Ele também se atualiza sozinho (`launcher/src/auto.rs`): confere o `launcher.json` assinado do
  release mais recente e, se houver versão nova, baixa, confere o SHA-256, se troca e reabre.
- `dll/`: o programa do Leonida RP, um mod nativo do FasterMP (`leonida_dinheiro.dll`, na pasta
  `mods\sixm-mods` do jogo). Liga ao personagem do servidor o dinheiro e as roupas do próprio jogo,
  entrega as armas do inventário do servidor e avisa o servidor de que está rodando (sem ele o
  servidor do Leonida RP não deixa entrar).

## Atualizações assinadas

Cada release traz `leonida.json` (versão e SHA-256 da DLL) e `leonida.json.sig`, a assinatura Ed25519
dele pela nossa chave de release. O launcher só instala o que essa chave assinou, e só uma versão
mais nova que a instalada. A metade pública da chave está em `launcher/chave-release.txt`.

## Compilar

As duas partes usam crates do FasterMP. Clone o FasterMP ao lado desta pasta (`../FasterMP`, na tag `p11.202`) e:

    cd dll && cargo build --release
    cd launcher && set SIXM_HOST_DLL=<sixm_host.dll fixado em host-source.json> && cargo build --release

## Licença

GPL-3.0-or-later, como o FasterMP (ver `LICENSE`).
