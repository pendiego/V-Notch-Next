# V-Notch Next - Termos de Uso

**Data de vigência:** 21 de dezembro de 2026
**Mantenedor:** pendiego
**Projeto:** https://github.com/pendiego/V-Notch-Next
**Aplica-se a:** versões oficiais do V-Notch Next para Windows e aos materiais do projeto nesse repositório, conforme o código-fonte na data de vigência (versão 0.4.3 e alterações posteriores). As licenças de código aberto citadas abaixo sempre prevalecem sobre este documento.

> **Importante:** o V-Notch Next é um projeto independente, gratuito e de código aberto. Não é um serviço pago nem hospedado. Este documento não altera a Apache-2.0 nem qualquer licença de terceiros, não retira direitos que a lei garante e que não podem ser renunciados, não concede direito algum sobre conteúdo de terceiros e não dá autorização de nenhum serviço online. Ele não promete proteção contra nenhuma reclamação jurídica.

## 1. Escopo e aceitação

Estes Termos abrangem os canais oficiais de distribuição do mantenedor, os recursos opcionais do aplicativo que usam a rede, a marca do projeto e a divisão de riscos, na medida em que a lei aplicável permitir. O assistente de instalação os exibe antes da instalação. Se você instalar ou usar o aplicativo depois de receber este aviso, pode ser considerado como tendo aceito os Termos, quando a lei permitir. Ler ou usar o código-fonte livremente licenciado não cria, por si só, restrições adicionais à licença de código aberto. Se você não concordar, não instale a versão oficial; seus direitos sob a licença de código aberto não são afetados.

## 2. Direitos de código aberto, atribuição e marca

O V-Notch Next é licenciado sob a Apache License 2.0; veja [LICENSE](../LICENSE). Você pode usar, modificar, fazer fork, redistribuir e vender cópias dele, em código-fonte ou em forma de objeto, nas condições dessa licença. Ao redistribuir, a seção 4 da Apache-2.0 exige que você entregue a licença aos destinatários, marque os arquivos que alterou, mantenha os avisos legais da forma de código-fonte e reproduza as atribuições do arquivo [NOTICE](../NOTICE). Estes Termos não proíbem a redistribuição que a licença permite e não revogam nenhuma concessão já feita.

O V-Notch Next é derivado do V-Notch, de w0otdev e colaboradores (https://github.com/w0otdev/V-Notch), também licenciado sob a Apache-2.0. Os autores originais são creditados como origem do código. Eles não são mantenedores deste projeto e não respondem por ele.

A seção 6 da Apache-2.0 não concede licença geral de marca, exceto o uso razoável e habitual para descrever a origem da obra. Não afirme ser o mantenedor, ser uma versão oficial nem ter o apoio do mantenedor. Diga claramente quando uma versão for modificada. Isso não impede referências descritivas nem usos que a lei permita.

O V-Notch Next não é afiliado, patrocinado nem endossado por Apple, Microsoft, Spotify, Google ou YouTube, OpenAI, Anthropic, LocalSend, Slint, GitHub, Hugging Face, Intel, OpenVINO nem por qualquer outra empresa ou projeto citado no aplicativo ou nos documentos do projeto. Seus nomes, logotipos e marcas pertencem aos respectivos titulares e são usados apenas para identificar um serviço, uma ferramenta ou um recurso de interoperabilidade.

O projeto não reivindica a propriedade de software, marcas, capas de álbuns, letras, vídeos, legendas, ícones, fontes ou pesos de modelos que pertençam a terceiros. Componentes de terceiros mantêm suas próprias licenças; veja [THIRD_PARTY_NOTICES](THIRD_PARTY_NOTICES.md). O toolkit de interface Slint é usado sob a Slint Royalty-free Desktop, Mobile, and Web Applications License 2.0, e o README do projeto exibe o selo "Made with Slint" que essa licença exige.

## 3. Funcionalidades e o que o aplicativo acessa

O V-Notch Next é uma sobreposição para Windows em estilo notch. Conforme os recursos que você usa e suas configurações, ele pode ler as sessões de mídia do Windows e os títulos e endereços das janelas do navegador, a área de transferência, os pixels da tela quando você inicia uma captura (para capturas de tela, OCR, leitura de QR code ou seletor de cores), o áudio do sistema, o áudio do microfone quando você aciona a digitação por voz, informações de Bluetooth e bateria, a carga do hardware, notificações de outros aplicativos, feeds de calendário que você adicionar e arquivos que você soltar nele. Ele guarda notas, lembretes e um histórico da área de transferência no seu dispositivo. Se a janela em foco recusar o texto da digitação por voz, a transcrição é enviada para a área de transferência do Windows como alternativa. A [Política de Privacidade](PRIVACY_POLICY_PT.md) lista o que é lido, o que é armazenado, para onde vai e como desativar. Estes Termos não são consentimento para nenhum recurso opcional nem para tratamento que exija consentimento separado pela lei.

Quem vê sua tela pode ver prévias da área de transferência, títulos de mídia e nomes de dispositivos no notch expandido.

O notch expandido ajusta sua altura ao conteúdo de cada página e agrupa os itens ociosos em uma linha, e a pílula recolhida ajusta a largura ao que mostra. Trata-se de uma mudança local de layout; não adiciona novo endpoint externo nem nova permissão (versão 0.4.3).

Use o aplicativo apenas em dispositivos e contas que você tem permissão para usar. Tenha cuidado especial em computadores compartilhados e com senhas, área de transferência, tela e abas do navegador. O histórico da área de transferência pode guardar conteúdo sensível que você copia. Confira as configurações antes de depender dele e não capture nem compartilhe conteúdo de outras pessoas sem permissão. Os indicadores de privacidade (microfone, câmera, captura de tela) são uma conveniência e não garantem segurança nem detectam intrusões. O aplicativo pode alterar configurações do sistema quando você pede, por exemplo o tema do Windows, o brilho do monitor, Wi-Fi, Bluetooth e suspender, bloquear, reiniciar ou desligar. Salve seu trabalho antes de usar esses controles. O aplicativo também pode manter o computador ativo, fixar uma janela em foco acima das outras, entrar em uma nova rede Wi-Fi com um perfil temporário sem guardar a senha, abrir links de reunião dos eventos do calendário, silenciar o microfone padrão pela pílula recolhida, pausar atualizações automáticas em segundo plano enquanto a Economia de bateria estiver ativa e ler os limites do GitHub Copilot pela CLI do GitHub.

Alterações de configurações entram em vigor e são salvas assim que você as faz, sem uma etapa separada de Aplicar ou Salvar. Isso inclui opções que ativam recursos opcionais de rede, serviços de terceiros ou outros recursos que exigem adesão: uma vez ativados, o recurso inicia o acesso ou a conexão descritos nestes Termos e na Política de Privacidade até que você o desative ou restaure as configurações. Importar um arquivo de configurações de outro computador aplica os valores na hora; por isso, confira o que ele ativa antes de importá-lo.

Os banners de notificação podem mostrar o aplicativo de origem, o ícone ou as iniciais, o título e uma prévia da mensagem. Se você compartilhar a tela, outras pessoas poderão ver essas informações.

## 4. Serviços externos e conteúdo

Alguns recursos conectam o seu dispositivo diretamente a serviços operados por terceiros. A Política de Privacidade lista os endereços exatos, os dados enviados e as configurações padrão. A disponibilidade, os direitos e as regras desses serviços podem mudar sem aviso, e o projeto não os controla. Os serviços usados pelo código-fonte atual são:

- GitHub, para verificar atualizações, mostrar o histórico de mudanças e baixar versões.
- Open-Meteo e ipwho.is, para o recurso opcional de clima. O ipwho.is descobre uma localização aproximada a partir do seu endereço IP.
- Provedores de letras: AMLL TTML DB (hospedado no GitHub), NetEase Cloud Music, Kugou, QQ Music, LRCLIB e lrc mux.
- Endpoints web do Spotify, para encontrar a faixa do Spotify que corresponde à música na busca de letras do AMLL TTML DB.
- Endpoints do Spotify Canvas (`open.spotify.com`, `api-partner.spotify.com`, `apic-desktop.musixmatch.com`, `spclient.wg.spotify.com`, `canvaz.scdn.co`), quando o Spotify Canvas estiver explicitamente ativado, para buscar vídeos em loop exibidos atrás das letras.
- YouTube, para legendas (pela interface de player Innertube) e para capas de faixas do navegador (imagens em miniatura e uma página de resultados de busca).
- O site que está tocando no seu navegador (por exemplo Twitch ou Kick), para o ícone e a imagem de capa que a página publica.
- Hugging Face, para baixar os modelos Whisper de voz que você escolher.
- OpenVINO (`storage.openvinotoolkit.org`), NuGet (`api.nuget.org`) ou GitHub, para baixar o motor local de digitação por voz quando você confirmar a instalação nas Configurações.
- Feeds de calendário iCal nos endereços que você informar.

**Letras e Canvas do Spotify.** As letras do Spotify vêm desativadas por padrão em novas instalações, e um arquivo de configurações de uma instalação antiga mantém o valor que já tinha. O Spotify Canvas também vem desativado por padrão e exige a confirmação de um aviso de adesão. Quando ativados e com o Spotify tocando, o aplicativo obtém um token de acesso anônimo do Spotify Web Player, sem conta do Spotify. Para isso, ele chama endpoints web de open.spotify.com, lê os scripts do web player e gera uma senha de uso único baseada em tempo a partir de um segredo embutido no aplicativo. Depois, pesquisa o catálogo em api-partner.spotify.com com esse token e uma identificação (user-agent) de navegador (e, para o Canvas, pode consultar o Musixmatch e endpoints do Spotify Canvas para obter o vídeo em loop). Esta não é uma API oficial ou documentada do Spotify, e o Spotify não a autorizou. Os termos publicados do Spotify limitam o acesso automatizado, a extração de dados e a contornação de medidas técnicas, e podem mudar a qualquer momento. A licença do software, o seu consentimento e este aviso não dão permissão do Spotify. Ative esses recursos somente se aceitar esse uso e o risco de o Spotify bloqueá-los, limitá-los ou agir contra o uso. Os demais provedores de letras também são consultados sem acordo com eles, com o título da música, o artista e, em alguns casos, o álbum e a duração.

**YouTube.** As legendas são pedidas ao YouTube sem autorização do YouTube, e as capas são buscadas em endereços públicos do YouTube. A licença do software não lhe dá direito de acesso ao YouTube nem ao seu conteúdo. Os [Termos de Serviço](https://www.youtube.com/static?template=terms) do YouTube limitam o acesso automatizado. Use esses recursos somente quando a forma de acesso e o uso do conteúdo forem permitidos a você. Se um uso é uso justo ou se enquadra em outra exceção depende da lei do seu país e dos fatos; o uso pessoal ou não comercial não é automaticamente permitido.

**Mídia e conteúdo obtido.** Metadados de músicas, letras, legendas e capas pertencem aos seus titulares. Exibi-los no aplicativo não lhe dá permissão para copiá-los, redistribuí-los, alterá-los, explorá-los comercialmente ou executá-los publicamente além do que os titulares e a lei permitirem. Nem estes Termos nem a licença de código aberto autorizam acesso ilícito a contas, contornação de medidas de segurança ou violação de direitos autorais. Isso não reduz nenhum direito lícito de interoperabilidade.

**Modelos e motores de voz.** Quando você pressiona baixar ou instalar, o aplicativo busca motores de digitação por voz e modelos Whisper no OpenVINO, NuGet, GitHub e Hugging Face. Cada motor e modelo tem sua própria licença e condições de uso, definidas pelos autores; leia-as antes de usá-los. Esses arquivos não fazem parte do projeto e não são licenciados por ele. Um arquivo de modelo que você escolher por conta própria é sua responsabilidade, inclusive quanto à licença.

**Feeds de calendário.** Você é responsável pelos endereços de feed que adicionar e pelo direito de ler esses calendários. Trate o endereço de um feed como uma senha.

## 5. Monitoramento de uso de IA e hooks de agentes de código

Estes recursos são opcionais e vêm desativados por padrão. A página de uso de IA executa ferramentas de linha de comando que você mesmo instalou, com o seu usuário, e mostra os limites que elas informam. As ferramentas que ela pode executar são a CLI do Codex (OpenAI), a CLI do Claude Code (Anthropic), a CLI do Antigravity (Google) e o OMP, que também pode informar limites do OpenCode Go (opencode.ai). O V-Notch Next não envia prompts nem requisições a modelos por conta própria e não tem conta com esses provedores; para o OpenCode Go, quando o OMP está ausente ou não tem entrada do OpenCode Go, ele chama o endpoint de uso do opencode.ai usando a chave de API salva pela sua CLI do OpenCode (lida do `auth.json` dela, de `OPENCODE_API_KEY` ou, no opencode v2, executando `opencode auth export`, enviada apenas para opencode.ai e nunca armazenada pelo V-Notch Next). As próprias ferramentas contatam seus provedores; portanto, os termos e políticas desses provedores se aplicam a esse uso, e cada ferramenta pode contar a chamada na sua conta ou nos seus limites. Só você é responsável pelas suas contas, assinaturas e pelo cumprimento dos termos desses provedores. Limites, nomes de planos e números de uso exibidos no aplicativo são uma cópia de conveniência do que a ferramenta informa, e podem estar atrasados ou errados; o painel do próprio provedor é a fonte oficial.

Se você pressionar os botões de instalação, o aplicativo altera arquivos de configuração de outros programas no seu dispositivo: a configuração da linha de status do Claude Code e os arquivos de hooks do Claude Code e do Codex. Ele faz uma cópia de segurança antes e remove somente o que adicionou quando você pressiona Remover. O auxiliar de hook então encaminha eventos do agente (como o nome do agente, a pasta de trabalho e uma breve descrição de uma chamada de ferramenta) ao aplicativo por um servidor local que escuta somente no seu próprio computador (`127.0.0.1`). Quando o indicador opcional de status do OBS estiver ativado, o aplicativo também se conecta apenas ao servidor OBS WebSocket local em `127.0.0.1`. Instale os hooks ou ative integrações locais somente se aceitar isso. O aplicativo não faz parte dessas ferramentas e não tem suporte delas.

## 6. LocalSend

O recurso opcional LocalSend permite enviar itens da área de transferência ou arquivos para um celular ou computador da sua rede local que execute o LocalSend. Ele vem ativado por padrão em instalações novas. Enquanto estiver ativado, funciona em segundo plano durante toda a sessão: anuncia o seu computador na rede, varre a rede local em busca de dispositivos e escuta nas portas TCP e UDP 53317 para que um celular encontre o seu computador. Nessa porta, ele também serve uma página de pareamento por HTTP sem criptografia: a aba LocalSend mostra o endereço dela como um código QR e, quando um celular abre a página, o aplicativo registra o seu computador nesse celular. A página de pareamento e os anúncios não são criptografados, e qualquer pessoa na mesma rede pode vê-los e ver o nome do seu computador no LocalSend. O aplicativo envia o conteúdo que você escolher ao dispositivo que você escolher; ele não aceita arquivos enviados para ele. O aplicativo aceita o certificado autoassinado do dispositivo receptor sem fixá-lo (sem pinning); por isso, não consegue provar que o dispositivo é quem diz ser. Use-o somente em redes em que você confia e confira o nome do destinatário antes de enviar. Você é responsável por escolher o destinatário e pelo conteúdo que enviar. Você pode desativar o recurso nas configurações. O recurso não é bloqueado pelo modo somente local. O LocalSend é um projeto separado, que o mantenedor não controla.

## 7. Atualizações e integridade das versões

Se a verificação automática de atualizações estiver ativada (é o padrão), o aplicativo pede ao GitHub a lista de versões deste projeto a cada inicialização. Uma nova versão só é baixada e iniciada depois que você pedir. O aplicativo confere o instalador com um manifesto assinado, usando uma chave pública embutida, e rejeita um instalador que não corresponda. Essa verificação não prova que todo arquivo obtido por outros meios seja genuíno: downloads manuais, espelhos, outras compilações e forks não são cobertos. Obtenha o aplicativo somente no [repositório oficial](https://github.com/pendiego/V-Notch-Next/releases). O Windows SmartScreen e programas antivírus podem emitir seus próprios avisos. O mantenedor pode alterar, pausar ou encerrar o projeto a qualquer momento. Não se promete suporte, cronograma de atualizações nem de correções de segurança, e isso não afasta nenhum dever imposto por lei.

## 8. Conduta e cumprimento da lei

Você é responsável por garantir que o seu uso do aplicativo e dos serviços de terceiros seja lícito e autorizado. Não use o nome ou a identidade do projeto para distribuir malware, apresentar uma versão como oficial, violar direitos de outra pessoa ou obter acesso não autorizado. Estas regras valem para os canais e a marca oficiais do projeto; não limitam a modificação nem a redistribuição que a Apache-2.0 permite. Ninguém é responsável pela conduta independente de outra pessoa apenas por usar o software.

## 9. Sem serviço pago, doações e suporte

O aplicativo oficial é gratuito. O projeto não vende assinatura, chave de licença nem serviço hospedado. Uma doação voluntária não compra garantia, suporte prioritário nem a propriedade do software, a menos que isso seja dito claramente no local da doação. O mantenedor não promete suporte, versões futuras, compatibilidade com serviços de terceiros nem disponibilidade ininterrupta.

## 10. Garantias e proteções obrigatórias

Na medida em que a lei permitir, o software é fornecido **"NO ESTADO EM QUE SE ENCONTRA" e "CONFORME DISPONÍVEL"**, sem qualquer garantia voluntária de funcionamento ininterrupto, comercialização, adequação a um fim específico ou não violação de direitos. O aplicativo funciona próximo ao sistema e pode interferir em drivers, janelas, áudio, câmera, área de transferência ou arquivos. Faça cópia de segurança de dados importantes e teste o aplicativo antes de depender dele. Serviços e conteúdos de terceiros não são mantidos pelo projeto. **Nada nestes Termos exclui ou limita garantia, remédio, dever de cuidado ou outro direito que não possa ser legalmente excluído**, inclusive os direitos dos consumidores.

## 11. Responsabilidade

Na medida em que a lei permitir, o mantenedor e os colaboradores não respondem por perdas indiretas, incidentais, especiais ou consequenciais decorrentes do uso das versões oficiais, quando essa exclusão for lícita. Isso inclui cobranças ou cotas consumidas em provedores de terceiros por ferramentas que você executa, credenciais ou dados expostos no seu próprio dispositivo ou por você compartilhar registros, arquivos de configuração ou capturas de tela, conteúdo enviado a um destinatário que você escolheu e medidas que um serviço de terceiros tome contra a sua conta pela forma como você o usa. O mantenedor não assume responsabilidade por indisponibilidades ou atos de terceiros apenas porque o aplicativo pode se conectar a eles. **Isto não exclui a responsabilidade por fraude, dolo, culpa grave, morte ou lesão corporal, nem qualquer outra responsabilidade que a lei não permita excluir.**

Você pode responder pelas perdas que a lei lhe atribuir se, de propósito, apresentar uma versão como o projeto oficial ou violar direitos por meio de uma redistribuição sob o seu controle. Estes Termos não impõem dever geral de defender ou indenizar o mantenedor pelo uso comum do aplicativo, pela culpa do próprio mantenedor ou por atos de uma plataforma que você não causou.

## 12. Reclamações sobre direitos autorais, conteúdo e segurança

O projeto não hospeda arquivos nem conteúdo de usuários. Se você acredita que código ou recursos que estão de fato no repositório oficial ou nas versões oficiais violam seus direitos, envie a obra em questão, sua titularidade ou autoridade, o caminho exato ou a versão, o conteúdo que você diz infringir, uma explicação e uma forma segura de resposta. Use as [Issues do GitHub](https://github.com/pendiego/V-Notch-Next/issues) para avisos sem dados sensíveis e o processo próprio do GitHub para denúncias de direitos autorais quando couber. Nunca publique senhas, tokens, documentos privados ou detalhes de vulnerabilidades em uma issue pública. O mantenedor analisará relatos fundamentados e poderá remover, substituir, creditar ou esclarecer o material, mas não promete resultado específico nem proteção legal de porto seguro (safe harbor).

## 13. Privacidade

A [Política de Privacidade](PRIVACY_POLICY_PT.md) explica o tratamento de dados de cada recurso, os destinatários, os registros e arquivos locais e os seus controles. Ela é um aviso e não renuncia a nenhum direito garantido por lei. Se ela divergir destes Termos quanto aos fatos do tratamento de dados, a divergência deve ser corrigida, e nenhum dos textos autoriza tratamento que não tenha sido informado.

## 14. Alterações

Uma alteração destes Termos recebe nova data de vigência e é publicada no repositório. Uma alteração relevante também deve ser comunicada nas notas de versão ou no aplicativo, quando for viável. Uma alteração não pode retirar uma concessão da Apache-2.0 já feita nem um direito que a lei lhe garanta. O uso continuado não vale como consentimento quando a lei exigir consentimento expresso. Se as versões oficiais forem encerradas, seus direitos sob as licenças de código aberto continuam nos termos dessas licenças.

## 15. Lei aplicável, disputas e foro

**Estes Termos não escolhem país, cidade, foro exclusivo nem arbitragem.** A lei aplicável e os tribunais competentes seguem as regras sobre conflito de leis, processo, defesa do consumidor e outras regras obrigatórias, considerando as partes e a disputa. Você pode tentar resolver uma disputa informalmente pelo contato do projeto, mas isso é voluntário e não é prazo de espera nem obstáculo a uma reclamação ou ação lícita. Você mantém as proteções obrigatórias do local onde normalmente reside ou de outra jurisdição aplicável. Uma cláusula de foro, se um dia for adotada, valerá apenas para o futuro e com aviso adequado.

## 16. Interpretação e divisibilidade

Se uma disposição não puder ser aplicada, somente essa parte é afastada, na medida em que a lei permitir, e o restante continua em vigor. Deixar de exercer um direito uma vez não significa necessariamente renunciar a ele. Estes Termos não transferem direito de propriedade intelectual de nenhum colaborador ou terceiro. A Apache-2.0 e as demais licenças de componentes regem o material que cobrem, e a lei obrigatória prevalece sobre qualquer termo em conflito. O texto em inglês é a versão canônica. As traduções para vietnamita e português do Brasil têm o objetivo de dizer o mesmo; se houver diferença, prevalece o texto em inglês na medida em que a lei permitir, e a diferença deve ser corrigida.

## 17. Contato e histórico do documento

Repositório oficial: https://github.com/pendiego/V-Notch-Next
Contato geral: https://github.com/pendiego/V-Notch-Next/issues (público; não compartilhe segredos).
Em vigor desde 21 de dezembro de 2026. Versões anteriores estão no histórico do repositório. Esta é uma publicação do projeto, e não uma declaração de que um advogado a aprovou ou de que o comportamento de um binário foi auditado.
