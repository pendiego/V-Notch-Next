# Enviar da bandeja do notch para um celular com LocalSend

## Contexto
O usuário do PC usa só o V-Notch-Next, sem instalar o LocalSend no PC. O celular usa o app oficial LocalSend. Esta entrega cobre só o **envio notch → aparelho** pelo protocolo LocalSend v2. O recebimento (aparelho → notch) saiu desta entrega e está descrito em [receber-localsend.md](receber-localsend.md); o `prepare-upload` que este plano responde com 403 passou a ser tratado lá.

Estado final (telas desenhadas em `docs/design/notch-design-native.figcraft`, partes `*localsend*` e `Pill/send-*`):
- Uma configuração nova, "Enviar para o celular com o LocalSend", desligada por padrão, na página File Tray logo depois de "Apagar itens sensíveis". Depois de aplicada, uma nota sob a dica diz que os aparelhos aparecem no menu do card enquanto a bandeja está aberta. Enquanto o toggle só mudou no rascunho (não aplicado), a nota não aparece e nada é descoberto (`Window/settings-filetray-localsend-off|draft|on`).
- Com a configuração salva ligada, o notch descobre os aparelhos LocalSend da rede por multicast ao abrir a bandeja.
- O menu ⋯ de um card da bandeja ganha um grupo "Enviar para <alias>", uma linha por aparelho, com o ícone de celular, entre separadores, logo depois de "Mostrar QR code". Para Private e senhas o grupo simplesmente não existe, sem linha de aviso (`Window/localsend-menu`, `Window/localsend-private-menu`).
- Texto vai como mensagem do LocalSend. Arquivos e imagens vão como arquivos.
- O andamento aparece no toast de status da bandeja, agora com ícone de estado na frente e, durante o envio, uma barra de progresso no fim. O toast fica visível enquanto o envio dura, inclusive na espera do aceite (`Window/localsend-waiting|progress|done|rejected|pin|nonet|portbusy`).
- Opcional, depois do resto: a pílula dobrada mostra o envio quando o notch recolhe (`Pill/send-waiting|progress|done|failed`, seção 7).

Fatos de protocolo já verificados (README de `localsend/protocol` e `packages/core/src/multicast/mod.rs` do repo `localsend/localsend`):
- O grupo multicast é `224.0.0.167:53317`.
- Um anúncio nunca é respondido por UDP. Quem ouve o anúncio responde com `POST /api/localsend/v2/register` (HTTP) ao aparelho que anunciou. Por isso o notch **precisa** de um servidor HTTP mínimo.
- A porta TCP é livre e vai no campo `port`.
- Envio: `POST /prepare-upload` (o aparelho decide aceitar) e depois `POST /upload?sessionId&fileId&token`.
- Respostas de `prepare-upload`: 204 = nada a transferir, 401 = PIN, 403 = recusado, 409 = ocupado.

## Abordagem

### 1. Mover a leitura de requisição HTTP para `vnotch-core`
Em `rust/crates/vnotch-core/src/agents/http.rs`, adicionar:
- `pub fn read_head<R: std::io::Read>(stream: &mut R) -> Result<(Vec<u8>, Vec<u8>), u16>`
- `pub fn read_body<R: std::io::Read>(stream: &mut R, body: &mut Vec<u8>, len: usize) -> Result<(), u16>`

O corpo é idêntico ao das funções privadas `read_head` e `read_body` de `rust/crates/vnotch-app/src/agents/server.rs` (linhas ≈171–204), com `TcpStream` trocado pelo genérico `R`.

Depois:
- Apagar as duas funções de `server.rs`.
- Importar as novas em `server.rs` pelo `use vnotch_core::agents::http::{...}` já existente.

`server.rs` continua chamando `read_head(stream)` e `read_body(stream, &mut body, len)` com a mesma assinatura, então nenhuma outra chamada muda.

### 2. Configuração `clipboard_localsend`
- `rust/crates/vnotch-core/src/settings/model.rs`:
  - Adicionar `pub clipboard_localsend: bool,` logo depois de `clipboard_capture_files` (≈ linha 333), com o doc `/// Find LocalSend devices on the network and offer "Send to" in the tray card menu.`
  - Em `impl Default`, adicionar `clipboard_localsend: false,` depois de `clipboard_capture_files: true,` (≈ linha 733).
  - A chave JSON fica `ClipboardLocalsend` pelo `rename_all = "PascalCase"` da struct. Não há bump de versão, porque o campo é aditivo com default.
- `rust/crates/vnotch-app/src/settings_ui/pages.rs`, em `FILE_TRAY`, logo depois do toggle `settings.trayDeleteSensitive`:
  ```rust
  Row::toggle("settings.trayLocalSend", |s| &mut s.clipboard_localsend),
  Row::note("settings.trayLocalSend.hint"),
  Row::note("settings.trayLocalSend.applied").when(localsend_applied).child(),
  ```
  com `fn localsend_applied(_: &NotchSettings) -> bool { crate::settings_ui::live::baseline().clipboard_localsend }`. O `Pred` recebe o rascunho; a nota usa o valor **aplicado** (`baseline()`), para não prometer descoberta antes do Apply.

### 3. Módulo novo `rust/crates/vnotch-app/src/localsend/`
Não há equivalente no repo. O crate `localsend` oficial é proibido pelo `deny.toml` (`ring`). Declarar `mod localsend;` em `main.rs`, na lista alfabética entre `mod local_time;` e `mod log;`.

Mudar `rust/crates/vnotch-app/Cargo.toml` para `reqwest = { workspace = true, features = ["blocking"] }`. O workspace já traz `native-tls` (SChannel) e `json`. Nenhuma outra dependência nova: UDP, TCP e multicast vêm de `std::net`.

#### 3a. `localsend/dto.rs`: formato do protocolo (serde)
```rust
/// Device info as LocalSend sends and expects it (announce, register, prepare-upload `info`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DeviceInfo {
    pub alias: String,
    pub version: String,
    pub device_model: Option<String>,
    pub device_type: Option<String>,
    pub fingerprint: String,
    pub port: u16,
    pub protocol: String,
    pub download: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub announce: Option<bool>,
}
#[derive(Serialize)] #[serde(rename_all = "camelCase")]
pub struct FileDto { pub id: String, pub file_name: String, pub size: u64, pub file_type: String, pub preview: Option<String> }
#[derive(Serialize)]
pub struct PrepareUpload { pub info: DeviceInfo, pub files: BTreeMap<String, FileDto> }
#[derive(Deserialize)] #[serde(rename_all = "camelCase")]
pub struct PrepareResponse { pub session_id: String, pub files: HashMap<String, String> }
```

A identidade do notch é montada em `mod.rs` como `DeviceInfo`, com estes valores:
- `alias = std::env::var("COMPUTERNAME")`, ou `"V-Notch"` se ausente ou vazio.
- `version = "2.1"`, `device_model = Some("Windows")`, `device_type = Some("desktop")`.
- `fingerprint` = `vnotch_core::agents::endpoint::token_hex` de 16 bytes de `getrandom::fill`, gerado uma vez por `Discovery`.
- `port` = porta do listener TCP (3c), `protocol = "http"`, `download = false`, `announce = None`.

#### 3b. `localsend/mod.rs`: `Discovery`, aparelhos e itens
```rust
pub const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 167);
pub const PORT: u16 = 53317;
/// A LocalSend device heard on the network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Phone { pub id: u64, pub alias: String, pub ip: Ipv4Addr, pub port: u16, pub https: bool }
pub struct Discovery { me: DeviceInfo, socket: UdpSocket, store: Arc<Mutex<Store>>, stop: Arc<AtomicBool> }
impl Discovery {
    /// # Errors  An `i18n` key: `clipboard.sendNoNetwork` or `clipboard.sendPortBusy`.
    pub fn start() -> Result<Self, &'static str>;
    pub fn announce(&self);
    pub fn phones(&self) -> Vec<Phone>;
    pub fn me(&self) -> DeviceInfo;
}
impl Drop for Discovery { fn drop(&mut self) { self.stop.store(true, Ordering::Release); } }
```

`Store` é privado: `HashMap<String /*fingerprint*/, (Phone, Instant)>` mais `next_id: u64`. Seu `upsert(&mut self, info: &DeviceInfo, ip: Ipv4Addr)` funciona assim:
- Mantém o `id` de um fingerprint já conhecido; um fingerprint novo recebe `next_id` (que avança).
- `https = info.protocol != "http"`.
- `port = info.port`, ou `PORT` quando vier 0.
- Renova o `Instant`.

`phones()` devolve os aparelhos vistos nos últimos 5 min, do mais recente para o mais antigo, no máximo 5.

`start()`, em ordem:
1. **IP da LAN.** `UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?.connect((GROUP, PORT))` e depois `local_addr()`. Isso não envia pacote nenhum. Se der erro, ou o IP for loopback, não especificado ou link-local `169.254.x.x`, retorna `Err("clipboard.sendNoNetwork")`.
2. **Socket UDP.** `UdpSocket::bind((Ipv4Addr::UNSPECIFIED, PORT))`; se der erro, retorna `Err("clipboard.sendPortBusy")`. Em seguida `join_multicast_v4(&GROUP, &lan_ip)` (erro também vira `clipboard.sendNoNetwork`) e `set_read_timeout(Some(500 ms))`.
   - `shortcut: sem SO_REUSEADDR (std não expõe); falha se outro app LocalSend usa 53317 no PC, que é o caso que esta função não precisa cobrir.`
3. **Listener TCP.** `TcpListener::bind((lan_ip, 0))`, com erro `clipboard.sendNoNetwork`, e `set_nonblocking(true)`.
4. Montar `me`.
5. **Threads.**
   - `"vnotch-localsend-udp"` roda o laço `recv_from` (buffer de 4096 bytes): a cada datagrama chama `handle_datagram`, e em timeout só confere `stop`.
   - `"vnotch-localsend-http"` roda `server::run` (3c).
   - As duas saem quando `stop` fica verdadeiro.

Funções auxiliares:
- **`fn handle_datagram(bytes: &[u8], from: SocketAddr, me: &str /*fingerprint*/, store: &Mutex<Store>)`**
  - Faz `serde_json::from_slice::<DeviceInfo>`.
  - Ignora JSON inválido, fingerprint igual ao nosso e origem que não seja IPv4.
  - Nos demais casos faz `upsert` com o IP de origem.
  - Não responde nada.
- **`announce()`**
  - Serializa `me` com `announce = Some(true)` e faz `socket.send_to(&json, (GROUP, PORT))` três vezes, com `thread::sleep` de 100 ms e de 400 ms entre os envios.
  - Ignora erros e só registra com `crate::log::info("LOCALSEND", ...)`.
  - Usa `try_clone()` do socket guardado em `Discovery`.
- **Itens a enviar**
  - Tipo: `pub enum Item { File { path: PathBuf, name: String, size: u64 }, Text(String) }`.
  - Função: `pub fn items(exports: &[String], text: Option<&str>) -> Vec<Item>`.
  - Cada export que é arquivo vira `File`, com `name` = `file_name` e `size` = `metadata().len()`.
  - Cada export que é pasta é percorrida recursivamente com `fs::read_dir`. Cada arquivo dentro dela vira `File`, com `name = "<pasta>/<caminho relativo com '/'>"`. Entradas ilegíveis são puladas.
  - Se `exports` estiver vazio e `text` não for vazio, devolve `vec![Item::Text(text.to_owned())]`.

#### 3c. `localsend/server.rs`: o servidor que recebe os `register`
```rust
pub(super) fn run(listener: TcpListener, me: DeviceInfo, store: Arc<Mutex<Store>>, stop: Arc<AtomicBool>)
```

Laço de `accept`:
- `WouldBlock` faz `sleep(200 ms)` e confere `stop`.
- Cada conexão aceita é tratada **na própria thread**, em sequência, porque as requisições são pequenas. A conexão recebe `set_nonblocking(false)` e timeouts de leitura e escrita de 5 s.
- Fluxo da requisição: `vnotch_core::agents::http::{read_head, parse_head, read_body, response}`.
- Mapeamento de `HeadError` para status: copiar `status_of` de `agents/server.rs`.

Rotas, comparando `head.method` e `head.path` exatos:

| Método e caminho | Ação |
|---|---|
| `POST /api/localsend/v2/register` | `read_body`, `serde_json::from_slice::<DeviceInfo>` (JSON inválido = 400). `upsert` com o IP do `peer_addr()` (só IPv4, senão 400). Responde `response(200, &serde_json::to_string(&me))`. |
| `GET /api/localsend/v2/info` | `response(200, me JSON)` |
| `POST /api/localsend/v2/prepare-upload` | `response(403, "{}")`. O PC ainda não recebe, e o celular mostra "recusado". |
| qualquer outro | `response(404, "{}")` |

#### 3d. `localsend/send.rs`: o envio
```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event { Progress(u8), Done, Failed(&'static str) }
pub fn spawn(target: Phone, items: Vec<Item>, me: DeviceInfo) -> Receiver<Event>
```

`spawn` cria um `mpsc::channel` e a thread `"vnotch-localsend-send"`, que chama `run(&target, items, &me, &tx)`. Em `run`:
1. **Cliente.** `reqwest::blocking::Client::builder()` com `.no_proxy()`, `.danger_accept_invalid_certs(true)`, `.danger_accept_invalid_hostnames(true)`, `.connect_timeout(5 s)`, `.timeout(None)`, depois `.build()`. Erro manda `Failed("clipboard.sendFailed")`.
   - `shortcut: certificado autoassinado aceito sem comparar seu SHA-256 com o fingerprint; não protege contra MITM na LAN, fazer pinning ao lembrar aparelhos.`
2. **Base.** `format!("{}://{}:{}/api/localsend/v2", if target.https {"https"} else {"http"}, target.ip, target.port)`.
3. **Arquivos.** `files: BTreeMap`, com id = índice do item em string (`"0"`, `"1"`, ...).
   - `File` vira `FileDto { file_name: name, size, file_type: mime(&name), preview: None }`.
   - `Text(t)` vira `FileDto { file_name: "message.txt", size: t.len() as u64 (via try_from), file_type: "text/plain", preview: Some(t) }`.
   - `mime` mapeia a extensão em minúsculas: png→`image/png`, jpg/jpeg→`image/jpeg`, gif→`image/gif`, webp→`image/webp`, mp4→`video/mp4`, pdf→`application/pdf`, txt→`text/plain`. O resto vira `application/octet-stream`.
4. **`prepare-upload`.** `POST {base}/prepare-upload` com `.timeout(Duration::from_secs(180))` (espera o aceite no celular) e `.json(&PrepareUpload { info: me.clone(), files })`.
   - Erro de rede manda `Failed("clipboard.sendFailed")`.
   - Status 200 é desserializado como `PrepareResponse`; falha de desserialização vira `sendFailed`.
   - 204 manda `Done` e encerra. É o retorno normal de uma mensagem de texto.
   - 401 vira `Failed("clipboard.sendPin")`, 403 `Failed("clipboard.sendRejected")`, 409 `Failed("clipboard.sendBusy")` e qualquer outro `Failed("clipboard.sendFailed")`.
5. **Uploads.** `total` = soma de `size` dos itens cujo id está em `response.files`. Para cada um desses itens, em ordem de id:
   - **URL.** `reqwest::Url::parse(&format!("{base}/upload"))` e depois `query_pairs_mut()` com `sessionId`, `fileId` e `token`.
   - **Corpo de `File`.** `reqwest::blocking::Body::sized(Counting { inner: File::open(path)?, sent: Arc<AtomicU64>, total, last: u8, tx: tx.clone() }, size)`.
   - **Corpo de `Text`.** `Body::from(t.into_bytes())`.
   - **`Counting::read`.** Soma os bytes lidos em `sent`, calcula `pct = sent * 100 / total.max(1)` em `u8` (via `try_from`, saturando em 100) e manda `Progress(pct)` só quando muda.
   - **Status diferente de 200, ou erro de rede ou arquivo.** Fazer `POST {base}/cancel?sessionId=...` ignorando o resultado, mandar `Failed("clipboard.sendFailed")` e encerrar.
6. Mandar `Done`.

### 4. Ligar o envio ao worker da bandeja
Em `rust/crates/vnotch-app/src/clipboard_feed/store_jobs.rs`:
- **Job novo.** `/// Materializes entries as files (or text) for a LocalSend send.` `PrepareSend(Vec<EntryId>),` no enum `Job`.
- **Reply novo.** `/// Data ready for a LocalSend send; None when the store failed.` `PrepareSend(Option<Prepared>),` no enum `Reply`.
- **Braço em `handle()`, ao lado de `Job::Drag`.**
  ```rust
  Job::PrepareSend(ids) => match prepare(ctx.host, &ids, true) {
      Ok(prepared) => ctx.reply(Reply::PrepareSend(Some(prepared))),
      Err(e) => { log::error("CLIPBOARD", &format!("send failed: {e}")); ctx.reply(Reply::PrepareSend(None)); }
  },
  ```
  O `prepare(..., true)` já exporta arquivos e imagens como arquivos temporários (`exports`) e põe o texto de uma entrada única em `payload.text`.

### 5. Página da bandeja: estado, descoberta, menu e envio
Isso vale para os dois shells: o Slint usa a mesma `ClipboardPage`, `build_rows` e `menu_action`.

**`widgets/clipboard_page/layout.rs`.** Acrescentar ao enum `MenuAction` a variante `SendToPhone(u64)`, que leva `Phone::id`. O enum continua `Copy`/`Eq`.

**`widgets/clipboard_page/mod.rs`.**
- Campos novos em `struct State`, todos com `None`, vazio ou `Vec::new()` em `State::new()`:
  - `localsend: Option<crate::localsend::Discovery>`
  - `localsend_tried: Option<Instant>`
  - `phones: Vec<crate::localsend::Phone>`
  - `send_target: Option<crate::localsend::Phone>`
  - `sending: Option<Sending>`
- Struct nova `struct Sending { rx: std::sync::mpsc::Receiver<crate::localsend::send::Event>, alias: String, exports: Vec<String> }`.
- **`fn sync_localsend(&self)`**
  - Se `crate::settings_ui::live::baseline().clipboard_localsend` estiver desligado: `st.localsend = None; st.phones.clear();` e retorna. **Não usar `current()`:** `live::preview` grava todo rascunho da janela de configurações em `current()` antes do Apply, e a descoberta na LAN não pode começar de um toggle não aplicado. `baseline()` devolve o valor aplicado da sessão aberta, e `current()` quando não há sessão.
  - Se `localsend_tried` estiver definido e tiver menos de 60 s: retorna.
  - Marca `localsend_tried = Some(Instant::now())`.
  - Se `localsend` estiver vazio, chama `Discovery::start()`. `Err(key)` faz `st.show_toast(Toast::new(Tone::Warn, i18n::tr(key)))` e retorna.
  - Por fim chama `announce()` em `localsend`.
- **Em `set_visible`, ramo `visible`.** Antes do `return`, depois de `st.synced = None;`: `drop(st); self.sync_localsend();`.
- **Em `fn poll(&self)`.** Depois do laço de replies, chamar `self.poll_localsend()`:
  - Se houver `localsend`, `st.phones = d.phones()`.
  - Se houver `sending`, drenar `try_iter()`:
    - `Progress(p)` faz `show_toast(Toast::progress(tr("clipboard.sendProgress").replace("{0}", alias).replace("{1}", &p.to_string()), p))`.
    - `Done` faz `show_toast(Toast::new(Tone::Done, tr("clipboard.sendDone").replace("{0}", alias)))`.
    - `Failed(key)` faz `show_toast(Toast::new(tone_of(key), tr(key).replace("{0}", alias)))`: `sendRejected`/`sendFailed` → `Tone::Failed`, `sendPin`/`sendBusy` → `Tone::Warn` (ver 5b).
    - Em `Done` e `Failed`: `let s = st.sending.take()`, depois `self.feed.send(Job::Release(s.exports))` com o `borrow` liberado antes.
- **Em `apply_other`, braço `Reply::PrepareSend(prepared)`.** Chama `self.start_send(prepared)`, definido em `actions.rs`.

**`widgets/clipboard_page/menu.rs`, em `single_rows`.**
- Depois do bloco `offers_qr` e antes de `rows.extend(management_rows(entry))`:
  ```rust
  if offers_send(entry) && !st.phones.is_empty() {
      rows.push(Row::Separator);
      for phone in &st.phones {
          let label = i18n::tr("clipboard.sendTo").replace("{0}", &phone.alias);
          rows.push(Row::Item(MenuAction::SendToPhone(phone.id), label, glyph::PHONE));
      }
      rows.push(Row::Separator);
  }
  ```
  Se o `management_rows` já começa com `Row::Separator`, não empurrar o segundo (o menu nunca mostra dois separadores seguidos).
- `rust/crates/vnotch-app/src/tray_icon_data.rs`: adicionar `pub const PHONE: &str`, o `DEV_PHONE` de `icon_data.rs` (canvas 256) reescalado para o canvas 16 dos outros glifos do menu (coordenadas ÷ 16), com doc `/// Phone (Phosphor DeviceMobile), the "Send to" rows of the card menu.`
- Mais `fn offers_send(entry: &ClipboardEntry) -> bool { !entry.is_personal && !entry.is_sensitive }`. Texto, imagens e arquivos entram, mas Private e senhas nunca saem pela rede.
- `build_rows` com várias entradas fica como está: envio só com uma entrada, que já pode ter vários arquivos.

**`widgets/clipboard_page/actions.rs`.**
- Em `menu_action`, braço `MenuAction::SendToPhone(phone) => self.send_to_phone(first, phone),`. O `multi_action` já ignora com `_ => {}`.
- **`fn send_to_phone(&self, id: EntryId, phone: u64)`**
  - Se `st.sending` existir: `show_toast(Toast::new(Tone::Warn, tr("clipboard.sendInProgress")))` e retorna.
  - Procura `st.phones` pelo `id`. Se não achar: `show_toast(Toast::new(Tone::Failed, tr("clipboard.sendGone")))` e retorna.
  - Senão: `show_toast(Toast::new(Tone::Waiting, tr("clipboard.sendWaiting").replace("{0}", &target.alias)))`, `st.send_target = Some(target)`, solta o `borrow` e faz `self.feed.send(Job::PrepareSend(vec![id]))`.
- **`pub(super) fn start_send(&self, prepared: Option<Prepared>)`**
  - Pega `st.send_target.take()`.
  - Se o alvo for `None`, ou `prepared` for `None`, ou `st.localsend` for `None`:
    - libera `prepared.exports` (se houver) com `Job::Release`;
    - se havia alvo, faz `show_status(tr("clipboard.sendFailed").replace("{0}", alias))`;
    - retorna.
  - Monta `items = crate::localsend::items(&p.exports, p.payload.text.as_deref())`. Vazio vira `sendFailed` e libera.
  - Senão: `st.sending = Some(Sending { rx: crate::localsend::send::spawn(target.clone(), items, discovery.me()), alias: target.alias, exports: p.exports })`.

Em `sync_localsend`, os `Err(key)` de `Discovery::start()` (`sendNoNetwork`, `sendPortBusy`) viram `Toast::new(Tone::Warn, ...)`.

### 5b. Toast de status com estado e progresso
Hoje o toast é só texto (`State.status: Option<(String, Instant)>`, `ClipboardView.status: Option<String>`, `StatusToast` em `ui/notch/pages/clipboard/overlays.slint`, some depois de `STATUS_TIME` = 2 s). O desenho pede, com a mesma anatomia em todos os estados: ícone de estado de 16 DIP à esquerda, texto, barra de progresso opcional à direita; largura acompanha o conteúdo até 520 DIP; o texto quebra em duas linhas no máximo (caso da porta ocupada).

- `widgets/clipboard_page/mod.rs`:
  - `pub(super) enum Tone { Info, Waiting, Progress, Done, Warn, Failed }` e `pub(super) struct Toast { text: String, tone: Tone, progress: Option<u8> }` com `Toast::new(tone, text)` e `Toast::progress(text, pct)`.
  - `status: Option<(Toast, Instant)>`. `show_status(message)` vira `show_toast(Toast::new(Tone::Info, message))`; os chamadores existentes continuam passando só texto por `show_status`, que fica como atalho.
  - O toast não expira enquanto `st.sending.is_some()` ou `st.send_target.is_some()` (a espera do aceite chega a 180 s). Ao terminar, `Done`/`Failed` voltam a expirar em `STATUS_TIME`.
- `slint_api.rs`: `status: Option<String>` vira `status: Option<StatusView>` com `text`, `tone: i32` (ordem do enum) e `progress: i32` (`-1` sem barra). Repassar em `bridge.slint` (`in property <string> status` vira `status-text`, `status-tone`, `status-progress`).
- `overlays.slint`, `StatusToast`:
  - Ícone de 16 DIP: `Waiting` três pontos animados, `Progress` seta, `Done` check, `Warn` triângulo, `Failed` X, `Info` nenhum (o toast "Copied" atual fica igual). Cores: accent para `Waiting`/`Progress`, verde para `Done`, âmbar para `Warn`, vermelho para `Failed`. O texto sempre diz o estado; a cor nunca é a única pista.
  - Barra de 64×4 DIP depois do texto quando `status-progress >= 0`.
  - `max-width` sobe de 420 para 520 DIP.
  - As cores seguem o tema atual do app; a paleta "Midnight" do board entra com o restyle geral, fora deste plano.

### 6. Textos (`Locales/*.json`, os 17 arquivos)
Inserir logo depois de `"clipboard.qrTooLarge"`, na mesma ordem em todos, com tradução real para cada idioma:
- `clipboard.sendTo`: "Send to {0}" / pt "Enviar para {0}"
- `clipboard.sendWaiting`: "Waiting for {0} to accept…" / "Aguardando {0} aceitar…"
- `clipboard.sendProgress`: "Sending to {0}… {1}%" / "Enviando para {0}… {1}%"
- `clipboard.sendDone`: "Sent to {0}" / "Enviado para {0}"
- `clipboard.sendRejected`: "{0} declined" / "{0} recusou"
- `clipboard.sendPin`: "{0} asks for a PIN, which isn't supported yet" / "{0} pede um PIN, que ainda não é suportado"
- `clipboard.sendBusy`: "{0} is busy with another transfer" / "{0} está ocupado com outra transferência"
- `clipboard.sendFailed`: "Couldn't send to {0}" / "Não foi possível enviar para {0}"
- `clipboard.sendGone`: "That device is no longer available" / "Esse aparelho não está mais disponível"
- `clipboard.sendInProgress`: "A send is already in progress" / "Já há um envio em andamento"
- `clipboard.sendNoNetwork`: "LocalSend needs a local network connection" / "O LocalSend precisa de uma rede local"
- `clipboard.sendPortBusy`: "Another app is using port 53317, so LocalSend devices can't be found" / "Outro app está usando a porta 53317; não dá para achar aparelhos LocalSend"

Inserir depois de `"settings.trayDeleteSensitive"`:
- `settings.trayLocalSend`: "Send to phone with LocalSend" / "Enviar para o celular com o LocalSend"
- `settings.trayLocalSend.hint`: "Lists nearby devices running the LocalSend app in the card menu. Windows may ask to allow network access the first time." / "Mostra no menu do card os aparelhos próximos com o app LocalSend aberto. Na primeira vez, o Windows pode pedir para liberar o acesso à rede."
- `settings.trayLocalSend.applied`: "Nearby devices appear in the card menu while the tray is open." / "Os aparelhos próximos aparecem no menu do card enquanto a bandeja está aberta."

Só se a seção 7 for feita, inserir depois de `clipboard.sendInProgress`:
- `clipboard.sendWaitingShort`: "Waiting" / "Aguardando"

### 7. Opcional: envio na pílula dobrada
Fazer só depois de 1–6 verificados. O envio sobrevive ao notch recolher (seção 5); sem isto, o usuário não vê o andamento com o notch fechado.
- `rust/crates/vnotch-core/src/pill_status/mod.rs`: variante `Chip::Send { alias: String, state: SendState }` com `pub enum SendState { Waiting, Progress(u8), Done, Failed }`.
- A bandeja publica o estado num `Arc<Mutex<Option<Chip>>>` lido por `pill_status` (o mesmo caminho do `Chip::Download`, `store(...)` + flag `changed`); `Done` e `Failed` saem depois de 3 s.
- `notch_ui/pill.rs`: desenhar como o `Chip::Download` (mesma largura, recuo e coluna de texto, `pill.rs` ≈554), sem redimensionar entre estados:
  - `Waiting`: ícone de celular, alias, três pontos accent e "Waiting".
  - `Progress`: seta accent, alias, barra fina accent sob o texto, "62%" alinhado à direita.
  - `Done`: check verde e "Sent to {alias}" (`clipboard.sendDone`).
  - `Failed`: X vermelho e "Couldn't send to {alias}" (`clipboard.sendFailed`).
  - O alias é cortado com "…" quando não cabe.
- Prioridade: abaixo de gravação OBS, acima de download.

## Arquivos e pontos críticos
- `rust/crates/vnotch-app/src/agents/server.rs`, `read_head`/`read_body` (≈171–204): saem daqui para `vnotch-core/src/agents/http.rs`.
- `rust/crates/vnotch-app/src/clipboard_feed/store_jobs.rs`, `prepare` (≈395): o comportamento com `as_files = true` define o que vira arquivo e o que vira texto.
- `rust/crates/vnotch-app/src/widgets/clipboard_page/menu.rs`, `single_rows` (≈72): ponto único de onde saem as linhas de menu dos dois shells.
- `rust/crates/vnotch-app/src/widgets/clipboard_page/mod.rs`, `set_visible` (≈421), `poll` (≈479), `apply_other` (≈505): ciclo de vida da descoberta e do envio. `hide_private_content` não deve mexer em `sending`, para o envio sobreviver ao notch recolher.
- `rust/crates/vnotch-app/src/widgets/clipboard_page/slint_api.rs` e `ui/notch/pages/clipboard/{bridge,overlays}.slint`: o toast muda de forma (5b); conferir os outros usos de `status` antes de trocar o tipo.
- `rust/crates/vnotch-app/src/settings_ui/live.rs`, `baseline()`: base da nota "aplicado".

## Verificação
Rodar em `E:/V-Notch-Next/rust`:

1. `cargo build -p vnotch-app`, uma vez, para atualizar o `Cargo.lock` com a feature `blocking`. Depois:
   - `cargo clippy --locked --workspace --all-targets`
   - `cargo test --locked -p vnotch-core agents::http`
   - `cargo test --locked -p vnotch-app`
2. `cargo tree -p vnotch-app -i ring` deve falhar com "did not match any packages", o que prova que `ring` não entrou na árvore.
3. Testes novos em `localsend/` (`#[cfg(test)]`). Todos rodam em `127.0.0.1` e sem rede externa:
   - **`dto`.** `serde_json::to_value(&DeviceInfo{...})` tem as chaves `deviceModel`, `deviceType` e `fingerprint`, e não tem `announce` quando é `None`. `PrepareResponse` lê `{"sessionId":"s","files":{"0":"t"}}`.
   - **`handle_datagram`.**
     - Um JSON de anúncio vindo de `192.168.1.50:53317` cria um `Phone` com esse IP e `https == true` (para `"protocol":"https"`).
     - O mesmo fingerprint de novo mantém o mesmo `id`.
     - O nosso fingerprint é ignorado.
   - **`server::run`.**
     - Listener em `127.0.0.1:0`; um `POST /api/localsend/v2/register` com o JSON de um aparelho responde 200 com o nosso `alias`, e o aparelho aparece no `Store` com IP `127.0.0.1`.
     - `POST /api/localsend/v2/prepare-upload` responde 403, e `GET /x` responde 404.
     - Depois `stop = true`; a thread termina.
   - **`send::run` contra um receptor falso.** O receptor é um `TcpListener` em `127.0.0.1` com HTTP puro, e o `Phone` usa `https: false`.
     - Com arquivo temporário de 10 bytes: o receptor responde 200 `{"sessionId":"s","files":{"0":"t"}}` ao `prepare-upload`. O corpo recebido tem `files["0"].fileName` igual ao nome do arquivo. O `upload` chega com `sessionId=s&fileId=0&token=t` e os mesmos 10 bytes. Os eventos terminam em `Progress(100)` e depois `Done`.
     - O receptor responde 403: o evento é `Failed("clipboard.sendRejected")`.
     - Com `Item::Text("oi")`: o receptor responde 204 e o evento é `Done`. O corpo do `prepare-upload` tem `preview == "oi"` e `fileType == "text/plain"`.
4. **Ponta a ponta manual.** Pré-requisitos: celular com o app LocalSend aberto, na mesma rede Wi-Fi do PC, e o V-Notch em execução fechado antes do passo seguinte.
   - Rodar `rust\target\debug\vnotch.exe`.
   - Em Configurações → bandeja de arquivos, ligar "Enviar para o celular com o LocalSend" **sem aplicar**, e abrir a bandeja do notch com a janela de configurações ainda aberta. Esperado: nenhum aviso do Firewall, nenhuma linha "Enviar para" no menu ⋯ e nenhum `LOCALSEND` no log (a descoberta não começou).
   - Clicar Apply e fechar a bandeja.
   - Reabrir a bandeja do notch e aceitar o aviso do Firewall do Windows para redes privadas. Esperado: agora a descoberta começa (`LOCALSEND` no log).
   - Fechar e reabrir o menu ⋯ de um card de texto. Esperado: linha "Enviar para <nome do celular>".
   - Escolher essa linha. Esperado: o celular mostra a mensagem, e o toast mostra "Enviado para <nome>".
   - Repetir com um card de arquivo. Esperado: o celular pede aceite. Aceitando, o arquivo é salvo e o toast mostra o progresso e depois "Enviado para …". Recusando, o toast mostra "<nome> recusou".
   - Abrir o menu de um card Private ou de senha. Esperado: nenhuma linha "Enviar para".
   - Com o toggle ligado e **sem** aplicar: a nota "aparecem no menu do card…" não aparece. Depois de Apply: aparece.
   - O grupo de envio do menu tem ícone de celular e separadores acima e abaixo, sem separador duplo.
   - O toast de espera fica na tela até o celular responder (mais de 2 s), com os três pontos; o de progresso mostra a barra; "Enviado" tem check verde; "recusou" tem X vermelho.
   - Desligar o Wi-Fi e abrir a bandeja com a configuração ligada: toast âmbar "O LocalSend precisa de uma rede local".

## Premissas e contingências
- Escopo confirmado: só envio do notch; o celular usa o app LocalSend oficial. Itens enviáveis: texto, imagens e arquivos, exceto Private e sensíveis. A descoberta é por multicast e a configuração vem desligada por padrão.
- **O celular não aparece em até 5 s após reabrir a bandeja, com o firewall liberado e o LocalSend aberto.** Ou seja, o aparelho não responde ao nosso anúncio com `register` porque anunciamos `"protocol":"http"`. Nesse caso, em `handle_datagram`, quando a mensagem recebida tiver `announce == Some(true)`, fazer também um `POST {proto}://{ip}:{port}/api/localsend/v2/register` com o JSON de `me`, usando o mesmo cliente `reqwest` blocking de 3d, numa thread curta. A resposta 200 traz a info do aparelho; fazer `upsert` com ela.
- **O `prepare-upload` falha em TLS com o SChannel contra o certificado do celular.** Registrar o erro com `log::error("LOCALSEND", ...)`. Não trocar a pilha TLS, porque `rustls` e `ring` são proibidos. Reportar ao usuário como limitação.
- **Um teste de configuração do `vnotch-core` compara a lista de chaves serializadas e falha com `ClipboardLocalsend`.** Atualizar a expectativa desse teste, sem renomear o campo.
