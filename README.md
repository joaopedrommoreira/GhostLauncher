# GhostLauncher

Launcher de jogos para Windows em tela cheia, no estilo de um console, feito para ser usado só com o controle.
Construído com Tauri, React, TypeScript e Rust.

## O que faz

- Biblioteca da Steam, da Epic Games e jogos adicionados por `.exe`, com capas do SteamGridDB.
- Mods pelo Vortex, da Nexus Mods, instalado e aberto direto pelo launcher.
- Instalar, jogar e desinstalar, com o controle virando mouse nas janelas das lojas.
- Sobreposição no botão Guia: tempo da sessão, print, sair do jogo, desligar.
- Modo desktop, ajustes de som, vídeo, Wi-Fi, Bluetooth e Windows Update.
- Backup dos dados para outra instalação.
- Atualização automática pelos releases deste repositório.

## Instalar

Baixe o instalador `GhostLauncher_..._x64-setup.exe` na página de [releases](https://github.com/joaopedrommoreira/GhostLauncher/releases/latest).
O instalador não tem certificado da Microsoft, então o SmartScreen avisa na primeira vez
(**Mais informações → Executar assim mesmo**). Requer Windows 10 ou 11 e um controle compatível com XInput.

## Antes de usar, saiba

Este projeto não é afiliado à Valve, à Epic Games, à Nuuvem nem ao SteamGridDB. As marcas são dos donos.

- **Epic:** não há acesso oficial para outros programas. Para ler a biblioteca completa, o launcher se
  apresenta como o app da Epic (como fazem o Playnite e o Legendary). A conta pode ser limitada ou bloqueada.
  Os jogos instalados aparecem sem login.
- **Steam:** o login é feito na página oficial. Alguns recursos usam interfaces não documentadas.
- **Sobreposição da Steam:** é desativada pelo launcher para liberar o botão Guia (dá para reativar nas Configurações).
- Logins ficam cifrados pelo Windows, só no seu PC, e não entram no backup.

## Desenvolver

Precisa de Node.js, Rust e as ferramentas de C++ do Visual Studio.

```powershell
npm install
npm run tauri dev
```

## Publicar uma versão

1. Aumente a versão em `src-tauri/tauri.conf.json` (e, por organização, em `package.json` e `src-tauri/Cargo.toml`).
2. Faça o commit e envie uma tag igual à versão:

```powershell
git tag v0.1.1
git push origin main v0.1.1
```

O GitHub Actions compila, assina e publica o release. O segredo `TAURI_SIGNING_PRIVATE_KEY` precisa estar
configurado no repositório. Quem quiser publicar um fork gera a própria chave com `npx tauri signer generate`
e troca a chave pública e o endereço em `tauri.conf.json`.

## Licença

[GPL-3.0](LICENSE).
