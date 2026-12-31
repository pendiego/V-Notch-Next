# Política de Privacidade - V-Notch Next

**Data de vigência:** 31 de dezembro de 2026

**Escopo:** a árvore de código-fonte atual do V-Notch Next (versão 0.2.3 mais as alterações posteriores no repositório). A disponibilidade dos recursos depende da compilação que você instalou.

**Mantenedor:** pendiego  
**Contato:** [github.com/pendiego/V-Notch-Next/issues](https://github.com/pendiego/V-Notch-Next/issues) (público; não publique segredos nem dados pessoais ali)

**Idiomas:** [English](PRIVACY_POLICY.md) · [Tiếng Việt](PRIVACY_POLICY_VI.md) · Português (Brasil)

> **Nota:** esta é uma tradução. O inglês é a versão canônica: se os textos divergirem, vale a versão em [inglês](PRIVACY_POLICY.md).

---

## 1. Introdução

O V-Notch Next é um aplicativo de desktop gratuito e de código aberto (Apache-2.0) para Windows. Ele recria uma sobreposição no estilo notch / Dynamic Island que mostra a mídia em reprodução, o status de bateria e Bluetooth, um histórico da área de transferência, um calendário, notas e lembretes, um temporizador, um mixer de áudio, monitores do sistema, ferramentas de captura de tela, um iniciador no estilo Spotlight e outras informações de contexto. É um aplicativo em Rust e Slint derivado do [V-Notch](https://github.com/w0otdev/V-Notch), de w0otdev e colaboradores, também sob Apache-2.0. Os autores originais são creditados como a origem do projeto; eles não mantêm nem operam o V-Notch Next.

Esta política explica quais dados o aplicativo lê, para onde eles vão, o que ele armazena e como você os controla. Ela descreve o comportamento do código-fonte disponível publicamente em [github.com/pendiego/V-Notch-Next](https://github.com/pendiego/V-Notch-Next).

**Princípio central:** o V-Notch Next prioriza o uso local. Ele não contém análise de uso (analytics), telemetria, publicidade, identificadores de rastreamento, envio de relatórios de falha ou logs, nem configuração remota. Não exige conta e o mantenedor não opera nenhum servidor de back-end. O aplicativo faz requisições de rede apenas para os recursos específicos listados na seção 2, e a maioria deles vem desativada por padrão ou só começa quando você pede.

Este documento descreve as práticas do próprio aplicativo. Ele não promete que serviços de terceiros, componentes do sistema operacional ou compilações modificadas não coletem dados. Terceiros que recebem uma requisição (por exemplo, o GitHub ou um provedor de letras) sempre veem seu endereço IP público e os metadados normais de conexão, e aplicam suas próprias políticas.

Termos usados aqui:

- **Local**: processado no seu computador e não enviado a lugar nenhum por esse recurso.
- **Transitório**: mantido apenas na memória enquanto necessário, nunca gravado em disco.
- **Padrão**: o valor da configuração em uma instalação nova. Um arquivo de configurações que já existe mantém o valor armazenado nele.

---

## 2. Destinos de rede em resumo

O V-Notch Next usa seu próprio cliente HTTP (TLS SChannel do Windows, respeitando o proxy do sistema). Todo destino que ele contata está nesta tabela. O "modo somente local" é descrito na seção 9.

| Destino | Recurso | Dados enviados (além do seu endereço IP) | Padrão | Controle |
|---|---|---|---|---|
| `github.com`, `api.github.com` (+ `objects.githubusercontent.com`, `release-assets.githubusercontent.com` para downloads) | Verificação de atualização, changelog "What's New", download do instalador | Requisições `GET` simples com um user-agent fixo. Sem token, sem ID de instalação, sem versão nos cabeçalhos. | **Ativado** (verificação ao iniciar o aplicativo) | Configurações → Sistema → Atualizações (verificação automática); modo somente local. O instalador só é baixado depois que você pressiona baixar/instalar. |
| `ipwho.is` | Clima: localização aproximada a partir do seu IP | Nada (o servidor deduz sua localização pelo seu IP) | Clima **desativado** | `enable_weather`, `allow_online_weather`, cidade manual (dispensa esta chamada), modo somente local |
| `geocoding-api.open-meteo.com` | Clima: busca de uma cidade manual | O nome da cidade que você digitou | Clima **desativado** | igual |
| `api.open-meteo.com` | Previsão do tempo | Latitude e longitude arredondadas para 4 casas decimais (cerca de 11 m) | Clima **desativado** | igual |
| `raw.githubusercontent.com` (AMLL TTML DB) | Letras sincronizadas | Um ID de faixa do Spotify no caminho da URL | Letras online **ativadas**; letras do Spotify **desativadas** em instalações novas | Letras online, letras do Spotify, modo somente local |
| `music.163.com` (NetEase) | Letras sincronizadas | Título e artista da faixa (busca), depois o ID da música | Letras online **ativadas** | Letras online, modo somente local |
| `lyrics.kugou.com` (Kugou) | Letras sincronizadas | Título, artista, duração | Letras online **ativadas** | igual |
| `c.y.qq.com` (QQ Music) | Letras sincronizadas | Título, artista | Letras online **ativadas** | igual |
| `lrclib.net` | Letras sincronizadas | Título, artista, álbum, duração | Letras online **ativadas** | igual |
| `api.lrcmux.dev` | Letras sincronizadas | Título, artista, duração | Letras online **ativadas** | igual |
| `open.spotify.com`, `open.spotifycdn.com`, `api-partner.spotify.com` | Busca anônima de ID de faixa do Spotify usada pelo provedor de letras AMLL (seção 5) | Código de senha de uso único e carimbos de data/hora para obter um token anônimo; depois título e artista como consulta de busca | Letras do Spotify **desativadas** em instalações novas | Letras do Spotify, letras online, modo somente local |
| `www.youtube.com` (`/youtubei/v1/player`, `/api/timedtext`) | Sobreposição de legendas do YouTube | O ID do vídeo do YouTube e o contexto do cliente; depois a URL da faixa de legenda que o YouTube devolve | **Ativado**, apenas enquanto a página Mídia está aberta e um vídeo do YouTube é detectado. Com **Letra na pílula recolhida** ligada (padrão desativado), também com a página Media fechada | Legendas, legendas do YouTube, inspeção de URL do navegador, modo somente local |
| `open.spotify.com`, `api-partner.spotify.com`, `apic-desktop.musixmatch.com`, `spclient.wg.spotify.com`, `canvaz.scdn.co` | Spotify Canvas: o vídeo curto em loop mostrado atrás da letra (seção 5) | Pedido de token anônimo como nas letras do Spotify; título, artista e duração para achar a faixa no Spotify (o Musixmatch é consultado quando a busca do Spotify não acha nada); o URI da faixa para pedir o Canvas; depois o download simples do vídeo | **Desativado**; ao ativar aparece um aviso que você precisa aceitar. Só com a página Mídia aberta, o Spotify tocando e as letras do Spotify ativadas | Spotify Canvas (Configurações → Mídia), letras do Spotify, letras online, modo somente local |
| `i.ytimg.com`, `www.youtube.com/results`, o `/favicon.ico` do site da aba ativa do navegador, a página que está tocando e a imagem de capa que ela indica | Capa de faixas do navegador/YouTube: a miniatura do YouTube tem prioridade quando o ID do vídeo é conhecido; caso contrário, o favicon do site substitui o ícone do navegador (ou capa ausente); em outros sites, a capa que a página publica (na Twitch e na Kick, a foto do canal) | O ID do vídeo; se desconhecido, o título da faixa (e o artista) como consulta de busca no YouTube; o host do site; o endereço da página sem query string nem fragmento, e sem cookies | **Ativado** | `enable_online_artwork_lookup` (sem linha em Configurações; edite `settings.json`), modo somente local |
| Hosts que você informa (`https://`, `webcal://`, `http://`) | Aba Calendário: feeds iCal e, enquanto **Próximo compromisso na pílula recolhida** estiver ligado (padrão ligado), com o notch fechado | `GET` com `If-None-Match` / `If-Modified-Since`; a própria URL do feed | Nenhum feed configurado | Fontes do calendário. **Não é bloqueado pelo modo somente local.** |
| `api.github.com`, pelo GitHub CLI (`gh`) que você instalou e no qual fez login | **Verificações do GitHub** na pílula recolhida (seção 3.18) | Uma consulta GraphQL dos seus pull requests abertos e dos repositórios com push mais recente, enviada pelo `gh` com o login dele; o V-Notch Next não lê o seu token | **Desativado** | Configurações → Verificações do GitHub; modo somente local |
| LAN: multicast `224.0.0.167:53317`, todos os endereços da sua /24 local na porta 53317, IP e porta do celular | LocalSend (envio e recebimento com celulares e PCs; este PC também aceita conexões TCP de entrada na porta 53317) | Veja a seção 7 | Ativado | `clipboard_localsend`; recebimento: `localsend_receive`. **Não é bloqueado pelo modo somente local.** |
| Somente `127.0.0.1` | Servidor de hooks de agentes de programação; cliente WebSocket do OBS | Veja as seções 6 e 8 | Desativado | `agents_status` / `agents_ask`; `pill_status_obs` ou a aba OBS. **Não é bloqueado pelo modo somente local.** |
| Seu navegador padrão | Links em que você clica (páginas de modelos do Hugging Face, páginas de uso dos provedores, página do projeto, busca na web do Spotlight) | O navegador, e não o V-Notch Next, contata o site. Na busca na web do Spotlight, o texto digitado é colocado na URL de busca (padrão `https://www.google.com/search?q=%s`). | Somente ao clicar | O modo somente local impede o V-Notch Next de abrir URLs |
| `opencode.ai` (OpenCode Go sem OMP), `api.github.com` (GitHub Copilot pela CLI do GitHub); programas que você inicia ou ativa: Codex, Claude Code, Antigravity CLI, CLI do GitHub (`gh`), OMP | Monitoramento de uso de IA (seção 6) | Quando o OMP está ausente ou não tem entrada do OpenCode Go e a chave do OpenCode Go está ativada, o V-Notch Next chama `GET https://opencode.ai/zen/go/v1/usage` com a chave salva pela CLI do OpenCode (`auth.json`), `OPENCODE_API_KEY` ou, no opencode v2, a chave obtida ao executar `opencode auth export`, num cabeçalho `Authorization`, um cabeçalho de ID de sessão do aplicativo e um user agent; a chave vai apenas para opencode.ai e não é armazenada, registrada em log nem exportada. Nos demais casos o V-Notch Next não envia nada por conta própria; esses programas contatam seus próprios provedores | Desativado | `enable_ai_usage_monitoring` e chaves por provedor; modo somente local |

Não existe nenhuma outra conexão de saída. Não há endpoint de telemetria, SDK de analytics, ID de instalação ou de dispositivo, envio automático de logs ou relatórios de falha, nem sondagens de conectividade ou de horário.

---

## 3. Dados que o aplicativo lê no seu dispositivo

A maior parte permanece na memória e nunca é gravada em disco nem enviada a lugar nenhum. "Armazenado" abaixo remete à seção 4.

### 3.1 Mídia em reprodução
Título, artista, álbum, duração, posição, aplicativo de origem e capa da sessão de mídia atual são lidos do Windows (System Media Transport Controls). Mantidos na memória. Usados em buscas de letras e capas apenas como descrito na seção 2.

### 3.2 Janelas do navegador e URLs
Quando a **Inspeção de URL do navegador** está ativada (padrão ativada), o V-Notch Next usa o UI Automation do Windows para ler títulos de janelas do navegador e URLs de abas/barra de endereço, para reconhecer a reprodução do YouTube e do Spotify, o ID do vídeo do YouTube e a origem do site ativo para busca de favicon e o endereço da página que está tocando, para buscar a capa. Mantidos apenas na memória. Desative em Configurações → Privacidade. Desativar também interrompe as legendas e as buscas de capa baseadas no ID do YouTube.

### 3.3 Janelas e processos
O processo e a classe da janela em primeiro plano/sob o ponteiro são lidos para detectar aplicativos em tela cheia, ocultação automática e modo invisível. Uma lista de janelas visíveis e IDs de processo é usada para identificar aplicativos de mídia. O estado das teclas `PrintScreen` e `Win+Shift+S` é consultado periodicamente para que o notch se oculte em capturas de tela. O V-Notch Next não instala hooks de teclado nem de mouse e não registra o que você digita; as teclas de atalho globais usam o mecanismo `RegisterHotKey` do Windows, que informa apenas o próprio atalho.

### 3.4 Área de transferência
Texto, imagens, arquivos e HTML copiados para a área de transferência do Windows são capturados no histórico da área de transferência (Configurações → Área de transferência: Desligada, Somente texto, Imagens e arquivos ou tudo; padrão: tudo ativado). O nome e o caminho do programa de origem são salvos com cada item. Aplicativos listados em `clipboard_excluded_apps` (padrão: 1Password, Bitwarden, KeePass, KeePassXC, Dashlane, LastPass, Enpass, NordPass) são ignorados. Texto com aparência sensível (origem em gerenciador de senhas, JWT, números de cartão, nomes de arquivos de segredo) é sinalizado e mascarado na pré-visualização; a exclusão automática de itens sensíveis vem desativada por padrão (60 segundos quando ativada). O armazenamento e os limites estão na seção 4. Não há uma chave geral para interromper a captura; desative os tipos que você não quer.

### 3.5 Captura de tela
Somente quando você pressiona uma tecla de atalho de captura. Capturas de tela, OCR (OCR integrado do Windows, local), leitura de QR (local) e o conta-gotas de cores trabalham a partir de uma cópia congelada do monitor sob o ponteiro. As capturas são salvas em `Pictures\V-Notch` (ou na pasta que você escolher) e/ou copiadas para a área de transferência (ambas ativadas por padrão). Nada é enviado. Clicar em um QR ou link da web em um cartão de captura o abre no seu navegador padrão. A skin Liquid Glass não captura a tela atrás do notch.

### 3.6 Áudio
O mixer de áudio lê a lista de dispositivos, o volume principal e as sessões por aplicativo (nomes, ícones, medidores de pico) enquanto a página Áudio está aberta. O visualizador de música analisa a saída do sistema (loopback) apenas na memória. Nada é armazenado nem enviado.

### 3.7 Bluetooth, baterias, energia
Dispositivos Bluetooth pareados, seus níveis de bateria e o estado do rádio; a bateria do sistema; e as baterias de receptores de 2,4 GHz e dispositivos HID com fio (atualmente receptores AULA e Logitech e relatórios genéricos de bateria HID). Para dispositivos HID, o V-Notch Next envia ao dispositivo um relatório de consulta do nível de bateria e lê a resposta; ele nunca grava configurações do dispositivo. Consultado apenas enquanto a página Bateria é exibida. Nomes e níveis dos dispositivos ficam em cache (seção 4).

### 3.8 Monitores do sistema, Wi-Fi, VPN, brilho, tema, energia
Contadores de CPU, RAM, GPU e taxa de transferência de rede; o nome da rede Wi-Fi conectada e as redes visíveis (SSID, intensidade do sinal) obtidos pela API WLAN do Windows (e `netsh wlan` para conexões com perfil salvo); se uma VPN está conectada; o brilho de monitores externos (DDC/CI). A aba Controles pode alterar o brilho, o tema claro/escuro do sistema e dos aplicativos (gravado em `HKCU`), os rádios de Wi-Fi e Bluetooth, ativar ou desativar manter ativo (`SetThreadExecutionState`), mudar o estado sempre no topo da janela em foco e executar bloquear, suspender, reiniciar e desligar com confirmação. Entrar em uma nova rede Wi-Fi usa um perfil WLAN temporário: a senha é passada ao Windows apenas para aquela conexão, nenhum perfil é salvo e o aplicativo não guarda nem registra a senha. A pílula recolhida mostra o tempo de chamada e o botão de silenciar o microfone enquanto um aplicativo de chamada usa o microfone; o botão só altera o estado de mudo da entrada padrão. A aba Calendário pode abrir links do Teams, Zoom ou Meet de eventos no navegador padrão. Todos os dados ficam na memória, exceto onde indicado acima.

### 3.9 Indicadores de privacidade
Quando os **Indicadores de privacidade** estão ativados (padrão ativado), o V-Notch Next verifica quais apps estão com um microfone aberto (sessões de áudio do Windows) e quais apps estão usando uma câmera (atividade de sensores do Media Foundation), e lê as entradas do registro `CapabilityAccessManager` do Windows e alguns marcadores de serviços e do registro de ferramentas de gravação conhecidas, para mostrar quando um microfone, câmera, captura de tela ou localização está em uso. Só os nomes dos apps são lidos, nunca o áudio ou o vídeo. Apenas na memória.

### 3.10 Notificações de outros aplicativos
Quando as **Notificações do sistema** estão ativadas (padrão ativado), o V-Notch Next usa o ouvinte de notificações do Windows (o Windows pede o seu consentimento) para mostrar como banner o nome do aplicativo, o título, o corpo e o logotipo das notificações toast. Para notificações de navegadores, a linha de atribuição do remetente (por exemplo `web.whatsapp.com`) é lida; quando `enable_online_artwork_lookup` está ativado e o modo somente local está desligado, o V-Notch Next busca o `/favicon.ico` desse site (limite de 2 segundos, teto de 1 MiB) e o usa no lugar do logotipo do navegador. Apenas na memória.

Para perceber notificações novas sem ler a lista a cada segundo, o aplicativo lê apenas o tamanho e a data da última gravação do log de escrita antecipada (WAL) do banco de notificações (`wpndatabase.db-wal`), nunca o conteúdo. Os dois valores ficam somente na memória e não são enviados a lugar nenhum. Vale para o código-fonte posterior à versão 0.5.0.

### 3.11 Steam, downloads, OBS (chips opcionais da pílula, padrão desativado)
O progresso de downloads da Steam é lido do local de instalação da Steam e dos manifestos das bibliotecas (somente leitura), e do contador de bytes gravados que o Windows mantém para o processo `steam.exe` em execução (apenas uma contagem; nenhum conteúdo de arquivo nem memória da Steam é lido). O progresso de downloads do navegador é derivado do crescimento de arquivos parciais na sua pasta `Downloads` (nunca gravada). Com o chip **OBS** da pílula ou a aba **OBS** ativados, o V-Notch Next se conecta somente ao servidor WebSocket do OBS em `127.0.0.1` (seção 8). A porta e a senha que você digita nas Configurações têm prioridade; o que ficar vazio é lido do próprio arquivo `obs-studio\plugin_config\obs-websocket\config.json` do OBS. Usa esses dados somente para essa conexão e não os copia nem registra em log. A aba **OBS** lê os nomes das cenas e envia ao OBS os comandos que você clica (gravação, transmissão, cena). **Conectar ao OBS** altera esse arquivo de configuração somente quando você clica e com o OBS fechado: liga o servidor WebSocket, exige senha e cria uma se não houver; para desfazer, desligue o servidor no OBS em Ferramentas → Configurações do servidor WebSocket.

### 3.12 Arquivos soltos na pílula
Os arquivos que você solta no notch recolhido ("prateleira") são mantidos como uma lista de caminhos apenas na memória.

### 3.14 Iniciador Spotlight
Aplicativos instalados (Menu Iniciar e pasta de aplicativos do shell), arquivos via Pesquisa do Windows (e Everything, se instalado), pastas locais que você adicionar e uma calculadora. Iniciar um item ou revelar um arquivo é feito pelo Windows. Uma lista de uso (veja a seção 4) é gravada a cada execução. "Pesquisar no navegador" entrega o texto digitado ao seu navegador padrão.

### 3.15 Agentes de programação
Quando a página Agentes é exibida ou o **status dos agentes** está ativado, o V-Notch Next conta processos chamados `codex`, `claude`, `agy` e `omp` a cada 2 segundos e lê os primeiros 4 KiB e os últimos 16 KiB do arquivo de sessão mais recente (`*.jsonl`) em `~/.claude/projects`, `~/.codex/sessions` e `~/.omp/agent/sessions` para obter o nome de um projeto. Apenas na memória. Veja também a seção 6.

### 3.17 Identidade do sistema
O nome do computador é usado como o nome do seu dispositivo no LocalSend (seção 7). Variáveis de ambiente como `USERPROFILE`, `APPDATA`, `LOCALAPPDATA`, `PATH`, `CLAUDE_CONFIG_DIR` são lidas para localizar arquivos e programas. O SID do seu usuário do Windows é usado para nomear o bloqueio de instância única. As notas e os lembretes que você digita são mantidos localmente (seção 4).

### 3.18 Avisos na pílula recolhida, teleprompter e lembretes
Cada item aqui funciona neste PC e, salvo indicação em contrário, não grava nada em disco nem envia nada.

- **Próximo compromisso** (ativado por padrão, só com uma fonte de calendário configurada): os feeds de calendário são atualizados com o notch fechado, e a pílula mostra o título (ou "Ocupado" com títulos ocultos), o tempo que falta e o link da chamada. O link só abre quando você aperta Entrar.
- **Verificações do GitHub** (desativado por padrão): enquanto ligado, o V-Notch Next executa `gh api graphql` cerca de uma vez por minuto (a cada 20 segundos enquanto uma verificação roda, com menos frequência após um erro) e lê número, título e estado das verificações dos seus pull requests abertos e o estado das verificações do branch padrão dos seus repositórios com push mais recente. Fica na memória; nada do GitHub é gravado em disco.
- **Teleprompter**: o roteiro é o texto da área de transferência que você cola com o botão, guardado em texto puro neste PC (seção 4). Seguir a **Voz** (desativado por padrão) usa o microfone padrão enquanto o teleprompter toca com ela ligada; o áudio é transcrito neste PC pelo mecanismo de digitação por voz (seção 3.6), e nem o áudio nem o texto reconhecido é salvo, digitado, copiado, registrado em log ou enviado.
- **Exclusão de capturas de tela**: enquanto o teleprompter aparece, a janela do notch pede ao Windows para ficar fora de capturas e compartilhamento de tela. É um esforço, não uma garantia: uma câmera ou algumas ferramentas de captura ainda podem gravá-la.
- **Seguir o monitor em foco** (desativado por padrão): duas vezes por segundo o app lê qual janela está em foco, sua classe de janela e em qual tela ela está, para mover o notch para lá.
- **Caps Lock e layout do teclado** (desativado por padrão): quatro vezes por segundo o app lê se o Caps Lock está ligado e o layout da janela em foco. Ele não lê o que você digita.
- **Lembretes de pausa e água** (desativados por padrão): o app lê há quanto tempo foi a última entrada de teclado ou mouse, para contar os minutos de uso. A contagem fica na memória e recomeça quando o app reinicia.

---

## 4. Dados armazenados no seu dispositivo

As configurações ficam em `%APPDATA%\V-Notch`; todo o resto fica em `%LOCALAPPDATA%\V-Notch`, salvo indicação em contrário.

| Item | Conteúdo | Proteção / retenção |
|---|---|---|
| `settings.json` e backups | Todas as preferências, teclas de atalho, cidade manual, pastas, fontes do calendário, ordem dos provedores. Até 10 backups rotativos `settings.bak-*.json` (cópias literais). | Cinco valores são selados com o DPAPI do Windows (prefixo `enc:`, legíveis apenas pelo seu usuário do Windows): as URLs dos feeds do calendário, a senha do WebSocket do OBS, o PIN do LocalSend (`localsend_pin`) e os campos legados de chave de API do YouTube e cookie do Spotify (não usados pelo aplicativo). Perfis `.vns` exportados não contêm segredos. |
| Histórico da área de transferência (`clipboard\`) | Itens, anexos, imagens, rótulos, nome e caminho do programa de origem | Criptografado com AES-256-GCM; as chaves são protegidas com DPAPI. Padrões: até 500 itens, 2 GiB, 30 dias (ajustável: 10–10000 itens, 64–16384 MB, 1–3650 dias); limpeza a cada hora. Um cofre pessoal opcional usa uma senha de 6 dígitos (PBKDF2-HMAC-SHA256, 600.000 iterações), com limitação de tentativas. Exclua itens ou a pasta a qualquer momento. |
| Cache do calendário (`calendar\`) | Uma **cópia em texto simples, sem criptografia** de cada feed iCal (títulos de eventos, locais, participantes) e seu ETag/Last-Modified. Os nomes de arquivo são um hash da URL do feed; a própria URL não é gravada. | Mantido até você limpar os caches ou excluir a pasta. |
| Notas e lembretes | `notes.json`, `reminders.json` | **JSON simples, sem criptografia.** |
| Roteiro do teleprompter (`prompter.json`) | O texto que você colou na aba Teleprompter (até 20.000 caracteres) | **JSON simples, sem criptografia.** Fica até você colar outro roteiro ou apagar o arquivo. |
| Log de execução `vnotch-rs.log` (+ `.old`) | Eventos e erros com data/hora: por exemplo, nomes de host de feeds do calendário (não as URLs completas), título e artista da faixa em buscas de letras, nomes de arquivos de aberturas do LocalSend que falharam | Sempre ativado no nível Info (sem chave para desativar). Gira quando uma nova sessão começa e aos 5 MiB. Toda linha passa por um filtro que mascara padrões comuns de chave, token, bearer, JWT e senha. Nunca enviado. "Limpar log" em Configurações o exclui. |
| Cache do clima | Cidade, previsão e a localização derivada do IP (latitude, longitude, cidade) com carimbos de data/hora | Previsão ocultada após 6 h; localização por IP resolvida de novo após 2 h. |
| Cache de atualização | Cache do feed de versões | – |
| Cache sem fio | Nome do dispositivo, nível de bateria, estado de carregamento | – |
| Uso do Spotlight | Contagens de execução, itens executados e o **texto da última consulta** (até 100 entradas), aplicativos fixados, apelidos | JSON simples. |
| Cores capturadas | Últimas 12 cores escolhidas | – |
| Arquivos recebidos pelo LocalSend | Na pasta de `localsend_save_dir`, ou na pasta Downloads do Windows quando vazia | Gerenciados por você. |
| Capturas de tela | Na sua pasta Imagens (ou em uma pasta que você escolheu) | Gerenciadas por você. |
| Certificado do LocalSend | `localsend-client.pfx`: autoassinado, identifica este PC para os celulares e criptografa as transferências que ele recebe; a senha é o texto fixo `vnotch` (não é um segredo) | Criado uma vez no primeiro uso do LocalSend executando o PowerShell `New-SelfSignedCertificate`; a entrada temporária no repositório do Windows é removida depois. |
| Cache do Spotify Canvas (`%APPDATA%\V-Notch\canvas_cache`) | Vídeos de Canvas baixados (`.mp4`), com nome derivado de um hash da URL | No máximo 8 arquivos e 64 MiB; arquivos com mais de 12 h são apagados. "Limpar cache" nas Configurações os apaga. |
| Arquivos da ponte do Claude | `ai-usage\claude.json`: apenas porcentagens de uso observadas e horários de redefinição. `claude-statusline-chain.json`: seu comando anterior de linha de status do Claude. | Veja a seção 6. |
| Endpoint dos agentes | `agents-endpoint.json`: porta de loopback, token por execução, ID do processo | Reescrito a cada inicialização. |
| Arquivos temporários | `%TEMP%\V-Notch\updates\` (instalador baixado), `%TEMP%\vnotch-claude-usage` (pasta de trabalho vazia) | – |
| Registro do Windows | `HKCU\Software\Microsoft\Windows\CurrentVersion\Run\V-Notch` (inicialização automática, **padrão ativada**), `HKCU\...\Uninstall\V-Notch`, `HKCU\Software\V-Notch`; `HKCU\...\DirectX\UserGpuPreferences` somente se você definir uma preferência de GPU; valores de tema claro/escuro somente se você usar esse controle | Removidos pelo desinstalador (valores de tema que você alterou não são revertidos). |
| Arquivos de instalação | `%LOCALAPPDATA%\Programs\V-Notch` (padrão), atalhos, `installed-files.json` | Removidos pelo desinstalador. |

"Limpar cache" em Configurações exclui os caches de clima e de atualização e outras pastas de cache. Logs do aplicativo, histórico da área de transferência, notas, lembretes e caches do calendário são separados; exclua-os como descrito na seção 12.

---

## 5. Provedores de letras, legendas e capas

Tudo isto é ignorado no modo somente local, e as letras são ignoradas quando as **Letras online** estão desativadas.

- **Letras.** Para a faixa atual, os provedores são tentados na ordem definida em `lyrics_provider_priority` (padrão: AMLL TTML DB, NetEase, Kugou, QQ Music, LRCLIB, lrc mux) até que um responda. Cada provedor recebe apenas os dados da seção 2.
- **Letras do Spotify (desativadas por padrão em instalações novas).** O provedor AMLL é indexado pelo ID de faixa do Spotify. Quando as **Letras do Spotify** estão ativadas e o Spotify para desktop está tocando, o V-Notch Next descobre esse ID agindo como o Spotify Web Player público sem fazer login: ele baixa a página e o script do web player de `open.spotify.com` / `open.spotifycdn.com` e solicita um token de acesso **anônimo** a `open.spotify.com` usando um segredo de senha de uso único (TOTP) embutido no aplicativo, apresentando um user-agent de Chrome para desktop. Em seguida, pesquisa o catálogo do Spotify em `api-partner.spotify.com` pelo título e artista da sua faixa, com cabeçalhos `Origin` e `Referer` no estilo de navegador. Nenhuma conta, cookie ou senha do Spotify é usado ou enviado, e o token não é armazenado. Essa abordagem não é oficial e não é endossada pelo Spotify; ela pode deixar de funcionar ou violar os termos do Spotify para o seu uso. Mantenha a configuração desativada se não quiser isso.
- **Legendas do YouTube.** Solicitam faixas de legenda ao YouTube por meio de sua interface interna de player, usando uma identidade de cliente Android. Exigem um ID de vídeo do YouTube detectado.
- **Spotify Canvas (experimental, desativado por padrão).** Quando você ativa e aceita o aviso, o V-Notch Next usa o mesmo token anônimo do Spotify Web Player para achar a faixa tocando (por título, artista e duração, com a API desktop do Musixmatch como alternativa), pede ao serviço de Canvas do Spotify o Canvas dessa faixa e baixa o vídeo (no máximo 16 MiB) de `canvaz.scdn.co`. Nenhuma conta, cookie ou senha do Spotify é usado. Desativar apaga o aceite; o aviso aparece de novo na próxima vez.
- **Capas.** Quando uma faixa do navegador ou do YouTube tem um ID de vídeo do YouTube conhecido, o V-Notch Next busca primeiro a miniatura desse vídeo no YouTube, mesmo que o Windows forneça uma capa (que pode ser o ícone do próprio navegador). Se o ID for desconhecido, só busca a miniatura quando o Windows não fornece capa, ou pesquisa no YouTube pelo título e artista da faixa e lê o primeiro resultado, com limite de até 8 segundos (2 segundos para a miniatura do ID conhecido) e teto de 4 MiB. Quando o Windows fornece apenas o ícone do próprio navegador, busca o `/favicon.ico` do site ativo (limite de 2 segundos, teto de 1 MiB) a partir da barra de endereço quando a inspeção de URL do navegador está ativada. Em um canal da Twitch ou da Kick, e em qualquer outra página HTTPS pública quando o Windows não fornece capa ou fornece só o ícone do navegador, baixa a página que está tocando (primeiros 256 KiB, limite de 5 segundos, sem cookies, sem query string) e a imagem de capa indicada nela (teto de 4 MiB). As imagens baixadas são usadas na memória.

---

## 6. Programas iniciados e arquivos gravados em outros aplicativos

O V-Notch Next inicia estes programas somente quando você ativa o recurso correspondente. Ele não envia dados aos provedores deles por conta própria, exceto no fallback de uso do OpenCode Go descrito abaixo.

- **Monitoramento de uso de IA (padrão desativado).** Quando o **Monitoramento de uso de IA** está ativado e a IA online não está bloqueada, o V-Notch Next executa: `codex app-server` (Codex), `claude -p /usage` com persistência de sessão, ferramentas e hooks desativados (Claude Code), `omp usage --json` (OMP, também para o OpenCode Go quando a chave dele está ativada), `opencode auth export` (OpenCode v2, quando necessário) e, se ativado, `agy -p /usage` (Antigravity CLI) e `gh api /copilot_internal/user` (GitHub Copilot). A saída deles (nome do plano, porcentagem de uso, horários de redefinição e, se você permitir, o rótulo da conta) é exibida no notch. Esses programas contatam a OpenAI, a Anthropic, o Google, a OpenCode (Anomaly/opencode.ai), o GitHub ou outros provedores com as suas próprias contas e sob os termos deles. Se o OMP estiver ausente ou não tiver entrada do OpenCode Go e a chave do OpenCode Go estiver ativada com a IA online permitida, o V-Notch Next chama ele mesmo `GET https://opencode.ai/zen/go/v1/usage`, enviando a chave de API salva pela CLI do OpenCode (`%USERPROFILE%\.local\share\opencode\auth.json`, entrada `opencode-go` ou `opencode`), `OPENCODE_API_KEY` ou, no opencode v2, a chave obtida ao executar `opencode auth export`, num cabeçalho `Authorization`, um cabeçalho de ID de sessão do aplicativo e seu user agent. A chave é enviada apenas para opencode.ai e nunca é armazenada, registrada em log ou exportada pelo V-Notch Next. Um caminho que você definir para o executável do Codex é executado como um programa; perfis importados não podem defini-lo.
- **Ponte da linha de status do Claude (somente quando você pressiona Instalar).** Grava uma entrada `statusLine` no `settings.json` do seu Claude Code para que o Claude Code execute `vnotch.exe --claude-statusline`. A ponte lê o JSON de status fornecido pelo Claude Code e armazena apenas porcentagens de uso e horários de redefinição. Se você já tinha um comando de linha de status, ele é encadeado e continua sendo executado (limite de 5 s). É feito um backup do arquivo. Remover restaura a sua entrada. O desinstalador remove a ponte.
- **Hooks de agentes de programação (somente quando você pressiona Instalar hooks).** Adiciona entradas de hook ao `settings.json` do Claude Code e ao `hooks.json` do Codex que executam `vnotch.exe --agent-hook`. Cada hook encaminha a um servidor de loopback em `127.0.0.1` o nome do agente, o evento, o ID da sessão, o **diretório de trabalho**, o nome da ferramenta, um **detalhe da ferramenta** de uma linha e qualquer pergunta feita pelo agente. O servidor só funciona quando o **status dos agentes** ou **agents ask** está ativado, aceita requisições com um token aleatório por execução, e os dados permanecem no seu PC. São feitos backups antes da edição e Remover exclui apenas as entradas que o V-Notch Next adicionou.
- **Outros programas executados a seu pedido ou para recursos:** `netsh` (conexões com perfil salvo e desconexões de Wi-Fi) e a API WLAN do Windows, PowerShell (criação de certificado), `shutdown` e o shell do Windows (ações de energia e execução de resultados do Spotlight), e o instalador baixado na atualização.

---

## 7. LocalSend (ativado por padrão)

Enquanto o **LocalSend** está ativado (`clipboard_localsend`), o V-Notch Next implementa o protocolo LocalSend v2 para enviar itens da área de transferência e arquivos a celulares e PCs da sua rede e para receber arquivos e texto deles. A descoberta e o servidor funcionam em segundo plano; um envio só começa quando você escolhe um dispositivo, e uma transferência recebida precisa da sua resposta, a menos que você ative a aceitação automática.

- **Descoberta:** anuncia-se por multicast UDP para `224.0.0.167:53317`, varre todos os outros endereços de cada uma das suas redes /24 locais na porta 53317 e responde a requisições em um servidor TCP vinculado a todas as interfaces de rede na porta 53317. Os anúncios contêm o nome do seu computador (como alias), `Windows` / `desktop`, a impressão digital do seu certificado, a porta e o protocolo. Requisições recebidas de "prepare upload" são tratadas como descrito em **Recebimento**.
- **Envio:** quando você escolhe um celular, os itens selecionados são enviados a ele, incluindo **nomes, tamanhos e tipos de arquivo e o conteúdo dos arquivos ou do texto**, por HTTPS (ou HTTP se o celular oferecer só isso), autenticados com o certificado da seção 4. Se o dispositivo receptor pedir um PIN, você o digita no notch e ele é enviado somente a esse dispositivo; o V-Notch Next não o guarda.
- **Recebimento:** enquanto `localsend_receive` estiver ativado (o padrão), outros dispositivos da sua rede podem oferecer arquivos e texto a este PC na porta TCP 53317. Cada oferta aparece no notch com o nome do remetente e os nomes e tamanhos dos arquivos, e nada é salvo até você aceitar; uma oferta que você não responder é recusada após 120 segundos. Somente com `localsend_auto_accept` (desativado por padrão) os arquivos são salvos sem perguntar, e mensagens de texto sempre são perguntadas. Os arquivos aceitos são gravados na pasta de `localsend_save_dir` (a pasta Downloads do Windows quando vazia) com os nomes dados pelo remetente; se o nome já existir, um número é adicionado, e o V-Notch Next nunca apaga esses arquivos. Uma mensagem de texto aceita fica na memória do aplicativo e não é gravada em disco. Só uma transferência roda por vez. Se você definir `localsend_pin`, o remetente precisa digitar esse PIN antes. As transferências de arquivos e texto usam HTTPS com o certificado da seção 4; somente os anúncios e a página de pareamento aberta pelo código QR usam HTTP sem criptografia, que qualquer pessoa na rede pode ler. Se o aplicativo não puder usar o próprio certificado, o recebimento fica desativado; o envio continua funcionando. Os arquivos salvos são marcados como baixados de outro computador (a Marca da Web do Windows), para que o Windows e os programas que os abrem os tratem como downloads, e o botão Abrir do notch só abre imagens, vídeos, áudios, PDFs e textos simples comuns; para os outros arquivos, ele só mostra o arquivo na pasta. Depois que você recusa uma oferta, o aplicativo ignora as ofertas daquele dispositivo por 60 segundos, e um dispositivo que faz mais de 5 ofertas em 60 segundos também é ignorado por 60 segundos. Nada sai da sua rede local e nada é enviado ao mantenedor. Os arquivos que você aceita vêm de outra pessoa: trate-os como qualquer outro download e desative o recebimento em redes em que você não confia.
- **Os certificados não são fixados (pinned).** Os celulares usam certificados autoassinados e o V-Notch Next os aceita sem verificar quem os assinou, como o protocolo permite. Qualquer pessoa na sua rede que responda como um dispositivo LocalSend poderia receber o que você enviar. Qualquer pessoa que alcance a porta 53317 pode lhe oferecer arquivos. Use o LocalSend apenas em redes em que você confia.
- O modo somente local não interrompe o LocalSend. Desative `clipboard_localsend` para interrompê-lo.

---

## 8. Conexões locais

- **Servidor de agentes:** `127.0.0.1` em porta aleatória, somente quando ativado (seção 6).
- **OBS:** quando o chip **OBS** da pílula ou a aba **OBS** está ativado, o V-Notch Next se conecta somente ao servidor WebSocket do OBS em `127.0.0.1` (a porta digitada; senão a do arquivo de configuração do OBS; senão 4455). A porta e a senha que você digita nas Configurações têm prioridade; o que ficar vazio é lido do próprio arquivo `obs-studio\plugin_config\obs-websocket\config.json` do OBS. Usa esses dados somente para essa conexão e não os copia nem registra em log. A aba **OBS** lê os nomes das cenas e envia ao OBS os comandos que você clica (gravação, transmissão, cena). **Conectar ao OBS** altera esse arquivo somente quando você clica e com o OBS fechado: liga o servidor WebSocket, exige senha e cria uma se não houver; para desfazer, desligue o servidor no OBS em Ferramentas → Configurações do servidor WebSocket.

Essas conexões não saem do seu PC.

---

## 9. Modo somente local

O **modo somente local** (padrão desativado) bloqueia: clima, verificação de atualização e changelog, download do instalador, consulta de uso de IA, busca de capas, letras e legendas e a abertura de URLs pelo aplicativo. Se o `settings.json` não puder ser lido, o V-Notch Next inicia com o modo somente local ativado.

Ele **não** bloqueia: os feeds iCal do calendário que você configurou, o LocalSend (descoberta na rede, envio e recebimento), as conexões de loopback do OBS e dos agentes de programação, e programas que você já instalou e que funcionam por conta própria (por exemplo, hooks dentro do Claude Code ou do Codex). Desative esses recursos individualmente se precisar de uma configuração totalmente offline.

---

## 10. Downloads opcionais e termos de terceiros

- **Bibliotecas de runtime opcionais.** O recorte inteligente de capas usa o ONNX Runtime e um modelo de detecção de objetos. O V-Notch Next não baixa nem distribui esses arquivos. Se você os colocar ao lado do aplicativo, o V-Notch Next os carrega; as licenças deles são as de seus editores.
- **Atualizações.** Os instaladores são baixados do GitHub Releases e só são aceitos se o tamanho e o SHA-256 corresponderem a um manifesto assinado com a chave do projeto embutida no aplicativo. Depois que você confirma, o aplicativo é encerrado e executa o instalador.

---

## 11. Crianças, segurança, compartilhamento

- **Crianças.** O V-Notch Next não é direcionado a crianças e não coleta dados de ninguém de forma intencional. Ele não coleta dados pessoais em nenhum servidor do mantenedor.
- **Segurança.** Segredos nas configurações e no histórico da área de transferência são criptografados com o DPAPI do Windows e AES-GCM. Isso protege contra outros usuários do Windows e contra cópias dos arquivos, não contra malware executado como você. Caches do calendário, notas, lembretes, uso do Spotlight e logs não são criptografados. O tráfego de rede usa TLS quando o destino o suporta, exceto feeds de calendário em `http://` simples ou celulares que você ou o protocolo utilizem. Nenhum método é perfeitamente seguro.
- **Sem venda nem compartilhamento.** O mantenedor não recebe nenhum dos seus dados, portanto não pode vendê-los nem compartilhá-los. As requisições descritas na seção 2 vão diretamente do seu PC ao destino.
- **Verificação do código-fonte.** O código-fonte é público; você pode auditá-lo e compilá-lo por conta própria.

---

## 12. Seus controles, exclusão e desinstalação

- **Configurações → Privacidade:** modo somente local, letras online, IA online, legendas, clima, indicadores de privacidade, inspeção de URL do navegador, limpar log. **Configurações → Sistema → Atualizações:** verificação automática de atualização. Outras chaves estão na página de configurações de cada recurso (tipos e exclusões da área de transferência, LocalSend, fontes do calendário, agentes, OBS e assim por diante).
- **Excluir dados:** use "Limpar log" e "Limpar cache" em Configurações; exclua itens da área de transferência na página da área de transferência; exclua arquivos em `%APPDATA%\V-Notch` e `%LOCALAPPDATA%\V-Notch` para todo o resto (configurações, notas, lembretes, cache do calendário, uso do Spotlight, certificado).
- **Desinstalar:** o desinstalador remove os arquivos instalados, atalhos, as entradas de registro de inicialização automática e de desinstalação, a pasta `%APPDATA%\V-Notch` e a pasta `%LOCALAPPDATA%\V-Notch`, exceto a subpasta `speech\` quando a caixa de manter fica marcada (configurações, backups, histórico da área de transferência, notas, lembretes, caches, logs, certificado, modelos de digitação por voz baixados quando não mantidos), os arquivos temporários do instalador e a entrada da ponte da linha de status do Claude. Ele mantém a pasta `speech\` com os modelos de digitação por voz baixados, a menos que você desmarque a caixa "Manter os modelos de digitação por voz baixados"; a desinstalação silenciosa também os mantém. Ele não exclui capturas de tela (estão na sua pasta Imagens) nem as entradas de hook adicionadas ao `hooks.json` do Codex e ao `settings.json` do Claude Code: use "Remover" em Configurações antes de desinstalar.
- **A inicialização automática vem ativada por padrão** após a instalação; desative em Configurações.

---

## 13. Alterações nesta política

A data de vigência acima muda quando esta política muda. A versão atual está sempre no repositório, e as versões anteriores estão no histórico dele. Alterações relevantes serão descritas nas notas de versão. Continuar usando o V-Notch Next após uma alteração significa que você aceita a política atualizada.

---

## 14. Contato

Abra uma issue em [github.com/pendiego/V-Notch-Next/issues](https://github.com/pendiego/V-Notch-Next/issues). As issues são públicas: não inclua dados pessoais nem segredos. Veja também os [Termos de Serviço](TERMS_OF_SERVICE_PT.md).
