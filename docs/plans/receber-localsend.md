# Receber arquivos e texto de aparelhos LocalSend no notch

## Contexto
O [plano de envio](envio-localsend.md) deixou o notch só como remetente: o servidor de 53317 respondia 403 a todo `prepare-upload`. Agora o notch também **recebe**. Quem envia é um celular ou PC com o app oficial LocalSend (protocolo v2). O recebimento só funciona enquanto a configuração `clipboard_localsend` aplicada está ligada, como a descoberta.

## O que o usuário vê
- Uma oferta chega: o notch abre na aba LocalSend e mostra um cartão com o nome do remetente, o número de arquivos e o tamanho total (ou o texto, para mensagem), com **Aceitar** e **Recusar**. A pílula fechada também mostra o recebimento.
- Aceitar: o cartão mostra o progresso. Ao terminar, mostra "pronto" por 30 s com a pasta ou o texto recebido. Falha ou cancelamento pelo remetente ficam 10 s. O usuário pode dispensar o cartão antes.
- Recusar limpa o cartão na hora. Uma oferta sem resposta é recusada (403) após 120 s.
- Mensagem de texto (um único arquivo de tipo texto com `preview`, como `isMessageRequestOf` do LocalSend): **Aceitar** responde 204 e guarda o texto na memória (`Saved.text`); nenhum arquivo é gravado. Recusar responde 403.
- Quando o aparelho que **recebe** exige PIN (resposta 401 ao `prepare-upload` do envio), a transferência vira `PinNeeded` e o cartão pede o PIN; `Hub::send_pin` refaz o mesmo envio para o mesmo aparelho.

## Estados do hub
`Hub` continua sendo o único dono das transferências (`hub.rs`); o recebimento entra em `Snapshot.incoming: Option<Incoming>` (`localsend/incoming.rs`):

| Estado | Significado |
|---|---|
| `Asking { until }` | Oferta esperando o usuário (ou o prazo de 120 s). |
| `Receiving { percent, done }` | Arquivos chegando. |
| `Done(Saved)` | Recebido: pasta e arquivos, ou o texto. |
| `Failed(&'static str)` | Erro, com uma chave de texto do i18n. |
| `Cancelled` | O remetente cancelou. |

Ações do usuário: `accept_incoming`, `decline_incoming`, `cancel_incoming`, `dismiss_incoming`. A pílula usa `SendPill { direction: Send | Receive, alias, state }` com `SendState::Asking` só no recebimento.

## Configurações
Página File Tray, logo abaixo de "Enviar para o celular com o LocalSend" (`settings_ui/pages.rs`). Os valores que ligam rede são lidos de `live::baseline()` (aplicados), nunca do rascunho.

| Chave JSON | Padrão | Efeito |
|---|---|---|
| `LocalsendReceive` | ligado | Aceita ofertas (cada uma é perguntada). |
| `LocalsendAutoAccept` | desligado | Salva arquivos sem perguntar. Texto continua sempre perguntando. Há um aviso âmbar enquanto está ligado. |
| `LocalsendSaveDir` | vazio | Pasta de destino; vazio é a pasta Downloads do Windows. Escolhida por um seletor de pasta, com "Usar Downloads" para voltar. |
| `LocalsendPin` | vazio | PIN que o remetente digita; até 12 letras ou números, vazio desliga. Guardado selado com DPAPI no disco, como `CalendarSources`, em claro só na memória; fica fora do `.vns` exportado e uma importação mantém o PIN local. |

As linhas dependentes ficam apagadas (com o motivo) enquanto o LocalSend ou o recebimento estão desligados. O campo do PIN só aplica ao sair da caixa (Enter ou foco), e um valor inválido mantém o anterior com um aviso.

## Regras de segurança
- **Pergunta primeiro.** Toda oferta pede aceite, salvo `LocalsendAutoAccept` para arquivos. Mensagem de texto nunca é aceita sozinha.
- **PIN.** Com `LocalsendPin` definido, o `prepare-upload` sem o PIN certo recebe 401, e o remetente o digita de novo. A comparação não vaza o tamanho do PIN.
- **Uma transferência por vez** em todo o hub: enquanto um envio roda, ou uma oferta está em `Asking` ou `Receiving`, outro `prepare-upload` recebe 409 e `Hub::send` é recusado (`clipboard.sendInProgress`).
- **Sessão presa ao IP.** O `sessionId` e os tokens por arquivo só valem para o IP que fez o `prepare-upload`; `upload` de outro IP, de arquivo ou token desconhecido, ou depois de cancelar, é recusado.
- **Nomes seguros.** O nome vem do remetente e é tratado como hostil: sem `..`, sem raiz nem letra de unidade, sem nomes reservados do Windows, sem caracteres inválidos; a estrutura de pastas do remetente fica dentro da pasta de destino. Um nome que já existe vira `nome (1).ext`.
- **Tamanho e espaço.** O total declarado é conferido contra o espaço livre antes de aceitar; o corpo recebido não pode passar do tamanho declarado do arquivo; o que falha no meio é apagado.
- **Texto só na memória.** Mensagem aceita nunca vai para o disco.
- **Rede.** Porta TCP 53317 de entrada; transferências por HTTPS com o certificado autoassinado do app, e HTTP puro só nos anúncios e na página de pareamento do QR. Nada sai da rede local. O modo somente local não desliga o LocalSend.

## Documentos e textos
Os três Termos de Uso (seção 6), as três Políticas de Privacidade (seção 7 e tabelas de rede e de dados) e o README descrevem o recebimento. Textos de tela em `Locales/*.json`, grupos `localsend.*` e `settings.trayLocalSend.*`; só en e pt estão escritos à mão, as outras línguas caem no inglês.

## Verificação
- `cargo test -p vnotch-core --profile dev-fast --locked settings`: padrões, ida e volta, `null`/chave ausente e o PIN selado.
- Em um Windows: celular envia arquivo e texto; recusa; aceita; remetente cancela; PIN certo e errado; dois envios ao mesmo tempo (o segundo recebe 409); `AutoAccept` ligado; mudar a pasta de destino; Wi-Fi público bloqueando a entrada.
