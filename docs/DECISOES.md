# Decisões de dependências

- `windows` (`=0.101.0`): acesso direto às APIs do Windows (Win32, Composition, Direct2D/DirectWrite, UI Automation, GDI, WIC, WinHTTP, winmm e DPAPI), com versão presa porque os nomes mudam entre versões.
- `windows-core`: tipos e interfaces básicas da família `windows` (COM, `HRESULT`, strings e utilitários de ligação com o Windows).
- `regex`: expressões regulares das regras de segurança e atalhos, copiadas do Python sem reescrever.
- `fancy-regex`: usado apenas nas 8 expressões regulares das regras de segurança que usam lookahead ou lookbehind.
- `serde` (com `derive`): serialização e desserialização de configuração, estado e mensagens trocadas com as IAs.
- `serde_json`: leitura e escrita dos arquivos JSON e do protocolo de uma linha JSON por mensagem com as IAs.

# Decisões da leitura de controles (3.2)

- **Leitura em thread auxiliar.** O prazo da UI Automation não corta listas clássicas do Windows: mil itens levam 2 s. A chamada roda à parte e o motor segue sem ela quando o prazo acaba.
- **Antes de encerrar o Noclip (fase 6):** chamar `UIInspector::esperar_leituras` com prazo curto. Se devolver `false`, encerrar com `TerminateProcess`; sair no instante em que uma leitura presa termina derruba o processo.
- **Página embutida.** Janelas como a do WhatsApp falham quando lidas inteiras. Nelas só a página do Chromium é lida, e a janela inteira é tentada de novo depois de 5 minutos.
- **Conferência do alvo em janela travada** é cortada em 400 ms no total (medido: 405 ms). Veja "Decisões do corpo real".
- **Abas em leitura separada**, e não junto dos controles como previa o plano: custam uns 35 ms, ficam 4 s em cache, e a leitura dos controles pula as abas fora da tela.

# Decisões dos realces na tela (5.6)

- **Mesmo dispositivo de vídeo da cápsula.** O programa principal cria os realces com `Realces::criar_com_motor`. Falta a `Capsula` entregar o compositor e o motor gráfico; entra quando os dois forem ligados (fase 4).
- **Diferenças de propósito em relação ao Python:** cantos mais redondos, tracejado de verdade (o Tk mostrava pontinhos), faixa de texto que não cobre a seta e tamanho que acompanha a escala do monitor.
- **Seta e textos em superfícies pequenas**, do tamanho deles. O resto é geometria do compositor.
- **Custo:** o processo não gasta processador com o alvo pulsando; o compositor do Windows gasta cerca de 3% de um núcleo enquanto ele está na tela.
- **Perda do dispositivo de vídeo:** ainda não há recriação, igual à cápsula. Resolver para as duas juntas.

# Decisões da captura e da imagem para a IA (3.3)

- **Foto por `BitBlt` sem `CAPTUREBLT`**, como no Python: com ele o cursor pisca.
- **O aviso de mudança só economiza fotos.** Ele diz "não mudou" apenas quando tem certeza; na dúvida, a área é fotografada. O Windows avisa também o que muda atrás de outra janela, então um vídeo por perto tira a economia, nunca o acerto.
- **JPEG pelo Windows (WIC)** no lugar de WebP e do Pillow: tamanho de 96% a 100% do Pillow e no máximo 0,25 dB abaixo. Na fase 4, o que o Python mandava em WebP passa a ir em JPEG.
- **`Cancelamento`** fica em `noclip-core`: tela, IAs, internet e motor usam o mesmo.
- **Monitor apagado conta como "não sei".** O DXGI fica em silêncio, mas as janelas continuam mudando e a foto vê. O Windows avisa quando o monitor apaga ou acende.
- **Parar o aviso** leva até 50 ms, mas pode chegar a 300 ms se a tarefa acabar enquanto o Windows ainda abre o vídeo (1 em cerca de 900). Na fase 4 o Esc responde antes de parar o aviso.
- **Não provado:** sessão bloqueada, tela de administrador (UAC), troca de resolução, dois monitores e monitor girado.

# Decisões de mouse, teclado e ganchos (3.4)

- **Envio pela metade:** se o Windows aceitar só parte dos eventos, o que ficou apertado é solto antes do erro. No Python o botão do mouse podia ficar preso.
- **Queda do programa:** `panic = "abort"` não roda `Drop`. A fase 6 chama `entrada::soltar_presas()` no tratador de queda.
- **Conferência do gancho:** o Windows desliga gancho lento sem avisar. A cada segundo o Noclip compara a última entrada do Windows com a última que o gancho viu e reinstala se perdeu alguma. Em janela de administrador isso reinstala à toa, uma vez por segundo e por 0,1 ms.
- **`Passagem` e `InputGuard::stop` esperam outra thread.** Quem chama não pode segurar trava que a cápsula ou o aviso também usem.
- **Colar pela área de transferência não foi portado:** o motor atual não usa.
- **Não provado sem a pessoa:** envio real, "você assumiu", Esc e reinstalação depois de o Windows desligar o gancho. O teste ao vivo é `examples/entrada.rs`.

# Decisões dos processos das IAs, internet e chave (3.5)

- **Filho e netos morrem com o Noclip.** Cada IA nasce dentro de um Job Object; se o Noclip cair, o Windows encerra a árvore inteira.
- **Só `.exe`.** Um `.cmd` ou `.ps1` do npm passaria pelo interpretador de comandos. Achar o `codex.exe` de verdade fica para a fase 4.
- **Prazo total.** O WinHTTP só conta por etapa; um vigia fecha o pedido quando o tempo total acaba ou quando se cancela.
- **Aquecer a conexão manda `HEAD /`**, sem chave e sem corpo. O Python abria só o TLS, e o WinHTTP não separa as duas coisas. Se for a hora de fechar, espera até 1 s.
- **Redirecionamento não é seguido**, para a chave nunca ir a outro endereço. HTTP sem TLS só em `127.0.0.1`.
- **Proxy do Windows** é usado sozinho; o Python não usava.
- **`Debug` nunca mostra conteúdo:** nem a chave, nem as mensagens da IA, nem a saída de um comando.
- **Códigos de erro novos:** `NOCLIP-E10` para processo e `NOCLIP-E11` para chave.
- **Não provado:** HTTPS com certificado válido, proxy de verdade e as IAs reais.

# Decisões da voz (3.6)

- **O microfone é de uma thread só**, que existe apenas durante a gravação. `start` volta na hora; `situacao` diz se está abrindo, gravando, se terminou sozinho ou se falhou.
- **Diferenças de propósito em relação ao Python:** os pedaços seguem a ordem de entrega (lá embaralhavam se o computador atrasasse), o pedaço que estava sendo gravado no `stop` é aproveitado (lá se perdia, até 50 ms do fim da fala) e o microfone fecha assim que bate o limite.
- **Aparelho mudo:** 3 s para o primeiro som, porque fone Bluetooth troca de modo, e 1 s depois disso.
- **Áudio só na memória**, zerado depois de usar. O bloco em base64 mandado à IA é uma cópia que a fase 4 precisa soltar logo.
- **Não provado sem a pessoa:** microfone de verdade, fone Bluetooth, microfone tirado no meio e microfone bloqueado na privacidade do Windows. O teste ao vivo é `examples/voz.rs`.

# Decisões do menu, diagnóstico e prints (5.7)

- **"Aparecer em prints" não recria as janelas.** O Python precisava destruir e refazer tudo; aqui só a marca do Windows muda, então o texto digitado e a seleção ficam.
- **Se o Windows recusar a marca,** o Noclip aparece nos prints, e o diagnóstico também.
- **Um aviso por vez.** Limpar o campo já avisa que o texto mudou, no meio do tratamento do envio. `Fila` guarda esse aviso até o atual terminar; antes ele se perdia.
- **O diagnóstico usa controles comuns do Windows**, que o leitor de tela já conhece, e rola quando não cabe. Os botões são desenhados aqui, porque o Windows só oferece os claros. "Copiar" (ou Ctrl+C) leva tudo em texto, para a pessoa mandar a quem vai ajudar.
- **A última queda fica em `queda.txt`:** data, versão, arquivo e linha do código. A mensagem do erro não vai, porque pode ter texto da pessoa. Queda dentro do Windows ou de um driver não passa por aqui e não é anotada.
- **Medidas só aceitam nomes fixos do código**, então nenhum texto da pessoa entra no diagnóstico.
- **Até a fase 4** o diagnóstico diz "Não" para o que ainda não foi ligado, e "Conectar" responde com falha na hora.
- **O atalho, desconectado, mostra e esconde a cápsula**, também no menu, na escolha da IA e num erro.
- **Não provado:** pisca mais curto que um quadro, troca real de monitor ou de escala e recusa real da marca em Windows antigo.

# COM do processo (correção da 3.2)

- **O COM fica ligado até o Noclip fechar.** O teste da leitura caiu uma vez dentro do `combase.dll` (0xc0000409). No registro da queda, a última thread de leitura desligava o COM do processo enquanto uma janela do próprio teste ainda o usava. `ComGuard::mta` agora chama `CoIncrementMTAUsage` uma vez.
- **Não provado:** a queda não se repetiu em 3.600 ciclos sem a correção, nem com ela. Se `combase.dll` com 0xc0000409 aparecer de novo, a causa é outra.

# Decisões do leitor de tela (5.8)

- **É novo:** a cápsula em Python era só uma imagem para o Narrador. Agora ela é um grupo chamado "Noclip", com cada botão, opção e liga/desliga pelo nome.
- **Só trabalha quando alguém lê.** Sem leitor, nada é montado. Depois da primeira leitura a árvore acompanha a tela mesmo para quem não pede avisos.
- **Os avisos saem com tudo solto.** O Windows pode pedir a cápsula de novo no meio de um aviso; nenhuma trava pode estar presa nessa hora.
- **Acionar não age na hora:** posta uma mensagem com o número da tela em que o botão estava. Se a tela mudou, ou se a pergunta de confirmação é outra, a mensagem é descartada.
- **Confirmar, assumir e erro interrompem a fala**; o resto espera a vez.
- **O botão do microfone fica de fora** até a fase 4 ligar a gravação.
- **Não provado:** Narrador e NVDA de verdade, falando.
- **Gravar o `estado.json` não espera mais o disco confirmar.** Com o disco ocupado, essa espera congelava a cápsula por até 0,36 s a cada troca de modo. O Python também não esperava. O risco é perder a última preferência se faltar energia no segundo seguinte.

# Decisões do Claude (4.1)

- **Uma conversa por processo.** Tudo que termina sem a resposta inteira (cancelar, prazo, queda) descarta o processo, então uma resposta atrasada nunca chega ao pedido seguinte.
- **Prazo vencido pode perguntar de novo.** No Python a segunda tentativa sempre falhava com "O agente Claude foi encerrado", porque a conversa já tinha sido descartada. Aqui ela abre outra.
- **Só `claude.exe`**, do `PATH` ou de `%USERPROFILE%\.local\bin`. O `.cmd` do npm fica de fora.
- **Da saída do login só se lê `loggedIn`**; o resto, que traz dados da conta, nunca aparece em erro nem em registro.
- **Não provado:** o Claude de verdade. Os testes usam `examples/claude_falso.rs`.

# Decisões do motor, um passo (4.2)

- **O motor não conhece o Windows.** Enxerga por `Screen`, age por `Hands`, espera por `Clock`. Por isso os testes interrompem o passo em cada chamada, uma por uma, sem mouse nem tela de verdade.
- **A pessoa assumir interrompe o passo inteiro**, que recomeça olhando a tela de novo. No Python uma espera continuava de onde parou.
- **O que já aconteceu é anotado antes de conferir a interrupção**: histórico, contagem e o texto digitado na barra de endereço. Senão um endereço em pedaços escaparia da política.
- **Clique comum não confere o botão de novo com o ponteiro em cima.** Muito botão muda de nome só de receber o ponteiro. A conferência é a vizinhança na foto, antes do gesto; só o atalho, que ninguém olhou, confere no meio.
- **Controle que não responde usa a posição lida.** `Screen::verify` também volta vazio para campo de senha e para janela lenta.
- **Depois de qualquer pausa a vigia é religada**, porque ela avisa uma vez só.
- **O histórico leva o nome do controle, nunca o texto digitado.**
- **Não provado:** mouse, teclado e janelas de verdade. Os testes usam imitações.

# Decisões do laço com a IA (4.4)

- **A resposta só vale para a tela que a IA viu.** Pausa, correção ou cancelamento durante a espera descartam a proposta e o Noclip olha de novo.
- **O pedido falado vai de novo quando a conversa é outra.** No Python o áudio ia uma vez só: se a conversa caísse ou enchesse, a IA nova não sabia o que fazer.
- **Pergunta cancelada é esquecida**, porque a pessoa não chegou a vê-la. Senão o pedido seguinte viraria a resposta dela.
- **Limite em zero é sem limite.** Quem encerra a tarefa é a IA, a pessoa ou a falta de avanço (`Patience`).
- **O modo Mostrar tem texto próprio.** O do Python mandava clicar, rolar e digitar para depois proibir, não dizia o formato de `highlight`, e com o Claude e o Codex dava erro antes de perguntar.
- **No modo Mostrar uma resposta recusada ganha outra tentativa**, como no modo Fazer.
- **`Event::Done` sai do 4.5**, não daqui.
- **Não provado:** uma IA de verdade e a tela de verdade. Os testes usam imitações.

# Decisões do Codex (4.6)

- **O processo fica, a conversa troca.** Cancelar ou vencer o prazo abre outra conversa no mesmo `codex app-server`; só uma queda abre outro processo.
- **Uma resposta atrasada nunca chega ao pedido seguinte:** só conta o que traz o `turnId` do pedido atual.
- **O que chega antes da confirmação do pedido é guardado**, não descartado. Senão o Noclip esperaria 60 s por uma resposta que já veio.
- **A mensagem do servidor nunca aparece para a pessoa**, porque pode trazer dados da conta.
- **Cancelado antes de saber o `turnId`**, não há o que interromper: o Codex termina a resposta sozinho e ela é descartada.
- **Não provado:** o Codex de verdade. Os testes usam `examples/codex_falso.rs`.

# Decisões do Gemini e do download (4.7)

- **As instruções fixas vão na frente do primeiro pedido de cada conversa.** O campo `_meta` com `systemPrompt`, do Python, nunca teve o formato confirmado.
- **Cancelar ou vencer o prazo troca de conversa, não de processo.** Só conta o que traz o `sessionId` do pedido atual.
- **Uma conversa aquecida que falhou ou venceu nunca vira erro para a pessoa:** o Noclip abre outra.
- **O login espera 5 minutos**, não 90 segundos: a pessoa ainda vai escolher a conta e digitar a senha no navegador. Cancelar continua imediato.
- **Só login pedido pela pessoa abre o navegador.** Se o processo cair no meio de uma tarefa e o login tiver vencido, a tarefa termina com o aviso.
- **O arquivo conferido é o que ganha o nome final.** Ele fica aberto, sem deixar ninguém escrever, desde o primeiro byte até a troca de nome.
- **O download não tem prazo total**, só 75 s por etapa: são 333 MB.
- **Não provado:** o `agy` de verdade, o login no navegador, o download pela internet e disco cheio. Os testes usam `examples/gemini_falso.rs` e um servidor em `127.0.0.1`.

# Decisões dos atalhos sem IA (4.3)

- **O atalho vem antes de abrir a conversa.** Pedido simples termina sem tocar na IA. Pedido falado, "continua" e "de novo" vão direto para ela.
- **Os quatro caminhos são separados** (`run_local_sequence`, `run_search_prefix`, `run_menu_pair`, `run_decider_choice`) e devolvem `ShortcutOutcome`.
- **Todo passo passa pela mesma política** de um passo da IA, com `is_shortcut`.
- **Uma correção no meio do atalho vai para a IA**, com o que já foi feito no histórico. No Python ela se perdia depois da primeira ação.
- **A foto só sai depois de todas as recusas:** janela privada, campo de senha, área fora da janela. Controle ou título privado ou perigoso nunca vira opção.
- **A resposta do Decider só vale se janela, título e pedido ainda são os mesmos**, e se a opção foi oferecida. Atrasada, é descartada.
- **No modo Mostrar a tela é lida antes de abrir a conversa:** se o alvo é óbvio, a IA nem é chamada.
- **A gravação de voz tem um dono só** (`Wav` em `Command`, sem `Clone`): ao ser solta, os bytes são apagados. `Controle::next_task` dá um controle novo por tarefa.
- **Não provado:** o Decider de verdade e a tela de verdade. Os testes usam imitações.

# Decisões da thread do motor (4.5)

- **Uma thread só** é dona da tela, das mãos, da IA e da conversa. A interface manda comandos e nunca espera.
- **Cancelar, pausar, corrigir e responder não entram na fila:** agem direto no `Controle` da tarefa atual.
- **Cada tarefa tem o seu `Controle`.** Um cancelamento antigo nunca pega a tarefa nova, e um que chega antes de ela começar vale.
- **Toda tarefa termina com exatamente um `Event::Done`**, mesmo cancelada ou deixada na fila ao fechar.
- **30 minutos sem pedido fecham a IA**, sem avisar. O próximo pedido, ou abrir o campo (`acordar`), reabre. A conversa tem prazo próprio e continua.
- **Reabrir nunca baixa nem pede login.** Se precisar, a tarefa termina com o aviso e a cápsula volta a "desconectado".
- **IA que caiu no meio** manda `Disconnected` antes do `Done`.
- **`Corpo::aquecer` só dá a partida e volta:** um pedido feito nesse meio tempo espera por ele.
- **Não provado:** as IAs de verdade e a tela de verdade. Os testes usam imitações.

# Decisões do corpo real (`crates/noclip/src/corpo.rs`)

- **Só liga peças prontas.** `criar` roda na thread do motor, porque WIC e UIA pertencem a ela. `montar` recebe o catálogo de programas, para a prova de vazamento usar um de mentira.
- **A cápsula nunca vai para a IA.** Fora da captura, não há o que fazer; com "Aparecer em prints" ligado, a área dela sai preta na foto.
- **Só a primeira janela visível do Noclip é ignorada em `changed_since`.** Quem monta a lista põe a janela de desenho da cápsula na frente.
- **`Passagem` não faz a cápsula piscar:** a janela de desenho já deixa o clique passar, e a que é escondida por um instante é a de entrada, que não tem desenho.
- **O PC não dorme nem apaga a tela durante a tarefa**, só enquanto a vigia está ligada.
- **Sem o gancho do Windows, a tarefa segue** e o Esc é lido direto a cada conferência.
- **Conferir um controle é uma ida só ao outro programa** (`UiaBackend::conferir`). Eram umas dez, cada uma com prazo de 400 ms: um programa ocupado segurou o Noclip por 4 s. Agora são 400 ms no total, numa thread auxiliar, e a conferência comum caiu de 4,7 ms para 0,3 ms.
- **`aquecer` pode levar até 400 ms** se o programa da frente não responde; o normal medido é 7 ms.
- **Testes que contam threads e alças rodam em processo próprio.** A pasta de aplicativos do Windows deixa dezenas de threads de reserva, sem crescer em 300 ciclos.
- **Não provado:** mouse e teclado de verdade por este caminho, a foto da tela com cor (monitor apagado) e o Decider de verdade.

# Decisões da integração (`crates/noclip/src/app.rs`)

- **Duas threads, uma fila de cada lado.** A cápsula manda comandos e nunca espera; o motor guarda o evento e acorda a cápsula. Do motor à cápsula: 0,2 ms na mediana, medido com 300 eventos.
- **A marca do `Acordador` baixa antes de esvaziar a fila.** Um evento que chegue durante o atendimento manda outro aviso; um aviso que caia no meio de outro é atendido em seguida.
- **O relógio de 50 ms da voz só existe durante a gravação.** A próxima leitura tem hora marcada: mexer no mouse não a empurra para depois.
- **Fechar nunca espera parado.** O motor pode estar esperando a thread da cápsula, então quem espera por ele é outra. Depois de 3 s, ou com leitura presa em outro programa, o Noclip solta teclas e botões e se encerra com `TerminateProcess`; os programas da IA caem junto.
- **Uma queda solta teclas e botões** antes de o processo morrer, e não escreve nada.
- **Sem preferência da pessoa, os destaques seguem a opção de animação do Windows.** Depois que ela escolhe no menu, vale a escolha.
- **O microfone aparece no leitor de tela como "Falar"**, e durante a gravação o botão de enviar vira "Parar de gravar e enviar".
- **Não há `unsafe` no crate `noclip`**: COM da thread, Esc, energia e encerramento ficam em `noclip-win/src/sistema.rs`.
- **Não provado:** IA, microfone, mouse e teclado de verdade com o programa inteiro.

# Decisões da IA padrão e do foco ao digitar

- **O padrão é Claude, `claude-sonnet-5-6`, esforço `low`** (o Python começava no Gemini). Só vale para quem não escolheu; preferência importada continua como está. Haiku só recebe `--effort` se a pessoa escolher.
- **Medido com `crates/noclip-win/examples/provar_ia.rs`:** IA de verdade, motor de verdade, PC simulado, quatro pedidos (salvar, cadastro, conversa, fatura). Seis rodadas alternadas, soma das medianas dos quatro pedidos, antes do conserto do foco: Sonnet low 24/24 em 13,5 s; Terra medium 24/24 em 25,3 s; Terra low 24/24 em 26,1 s; Haiku 5.5 medium 13/24 em 18,0 s; Haiku 5.5 low 11/24 em 22,6 s.
- **Não digita quando o Windows diz que nenhum campo está com o foco.** Só quando a tela mostra um campo editável; espera 120 ms e olha de novo, porque o passo anterior pode ter acabado de abri-lo. Avisa a IA uma vez por janela e por pedido: se ela insistir, digita, para não travar em programa que informa o foco errado. Depois do conserto: Sonnet low 12/12, Haiku medium 10/12.
- **Os avisos do próprio Codex ficam desligados no `thread/start`** (permissões, ambiente, colaboração, apps). Eles diziam "somente leitura" e o Terra às vezes recusava o pedido. A caixa de areia continua `read-only`: quem age é o Noclip. Depois do conserto: Terra medium 24/24, nenhuma recusa.
- **Não provado:** estes pedidos numa tela de verdade.

# Decisões da primeira abertura, do menu e da atualização (6.1, 6.2, 6.4, 7.1)

- **Sem escolha em `config.json`, vale a IA que já está no PC**, nesta ordem: Claude, Codex. Nenhuma: a cápsula abre perguntando qual usar. A escolha grava, reabre e já conecta (`--esperar <evento> --conectar`).
- **Falta o programa ou o login:** um cartão explica e abre a página oficial ou o login do próprio programa da IA, numa janela dele. O Noclip não instala programa de terceiros. Ao abrir sozinho, só o login vencido aparece.
- **Trocar de IA pelo menu grava e reabre o Noclip.** Modelo e esforço eram da IA anterior: voltam ao padrão. Arquivo que não dá para entender fica como está, e a pessoa é avisada.
- **"Apagar meus dados" pede dois cliques** com pelo menos 0,4 s entre eles; mudar de ideia desarma. A pasta `%LocalAppData%\Noclip` some depois que tudo fechou.
- **Reabrir:** o Noclip novo recebe `--esperar <evento>`, espera o anterior soltar a vez por até 15 s e avisa quando está na tela.
- **Atualizar:** só com o Noclip há 30 minutos sem uso, que é também quanto dura a memória da conversa. Assinatura conferida antes de ler o manifesto; tamanho e SHA-256 conferidos durante o download; `--conferir` antes da troca. Sem aviso da versão nova em 20 s, a anterior volta.
- **`ATUALIZACAO` em `main.rs` está vazio:** enquanto não houver endereço e chave, o Noclip não procura nada na internet. `ferramentas/publicar.ps1 -CriarChave` cria a chave fora do repositório.
- **Atalho ocupado** (por outro programa): vale Ctrl+Alt+Shift+M, e a cápsula mostra esse.
- **O teste de 8 horas (7.3) saiu do plano**, por decisão do usuário.
- **`ferramentas/pc_limpo.ps1`** instala, usa e desinstala dentro do Windows Sandbox.
- **A volta para a versão anterior troca nomes, não usa `ReplaceFileW`:** ele recusa um programa em execução, e quem volta é justamente o anterior, ainda aberto. Provado com o Noclip de verdade e um servidor local: versão boa em 3,7 s, versão muda de volta em 20,1 s, assinatura errada ignorada.
- **Não provado:** página e login de verdade; atualização pela internet de verdade; erro 1177 do `ReplaceFileW`; PC limpo.

# Decisões da marca

- **O símbolo é desenhado no código** (`formas.rs`). Vetores, PNGs e o gerador ficam em `saida/identidade/noclip`, fora do git; o ícone é `ferramentas/noclip.ico`.
- **Magenta é a única cor de destaque.** Verde só no certo de "terminou", vermelho para erro e apagar, laranja para o agente.
- **As provas gravadas do Python continuam valendo**, menos as da aparência: a ilha não se parece com a cápsula de lá.

# Decisões dos agentes (`agente.rs`, `motor/passar.rs`)

- **A IA do Noclip passa o trabalho com a ação `agent`** e termina o pedido na hora. O agente roda numa thread própria (`NoclipAgente`), sem janela, e a pessoa continua pedindo outras coisas. Um por vez.
- **Uma pergunta por pasta.** Se a pessoa não falou de agente, pergunta mesmo com a pasta liberada: a IA pode ter lido a ideia numa página. Pasta do Windows, raiz do disco e a pasta inteira da pessoa nunca são aceitas.
- **Publicar depende das palavras da pessoa**, não do que a IA escreveu. Pedido falado nunca publica, porque a gravação não vira texto aqui.
- **Claude Code:** cada ferramenta que ele não libera sozinho passa por `agente::julgar`. Edição fora da pasta, `.git`, comando destrutivo e ferramenta desconhecida são negados sem perguntar. Não há caixa de areia do Windows: um script do próprio projeto pode fazer o que quiser, e as regras de comando são por texto.
- **Codex:** quem limita é a caixa de areia dele (`workspace-write`): não grava fora da pasta e só tem rede se for para publicar. Ele pode não conseguir gravar no `.git`.
- **Esc não para o agente;** o quadrado da cápsula, "para o agente" e fechar o Noclip param, com os programas que ele abriu. Trocar de IA espera ele acabar.
- **O fim fica na cápsula até a pessoa ver**, e só aparece quando não há outro pedido nela.
- **Pastas liberadas e a última conversa de cada uma** ficam em `agentes.json`, na pasta de dados.
- **Provado com os programas de verdade** (`examples/provar_agente.rs`, projeto pequeno): os dois corrigiram o erro, rodaram os testes e seguiram a conversa. Claude 16,7 s e 11,6 s; Codex 47,8 s e 19,7 s.
- **Provado com a IA de verdade** (`provar_ia PASTA agentes claude-sonnet-5-6:low`, agente de mentira): sete pedidos em sete, quatro que pedem agente e três que não. Uma rodada só.
- **Não provado:** um projeto grande e o caminho inteiro, do pedido na cápsula ao agente de verdade.

# Decisões da ilha (`vistas.rs`, `cena.rs`, `janela.rs`)

- **Aprovada pelo usuário em 24/12/2026**, entre três propostas (`saida/identidade/noclip/design`). Tomou o lugar da cápsula de vidro, das orbes e da borda magenta.
- **Preta e colada no topo.** Um fundo sólido não precisa fotografar o que está atrás, e com isso saíram a captura ao vivo e o modo fumê. Ela anda só para os lados; a altura guardada de antes não vale mais.
- **O corpo é um corte só**, que a mola estica no compositor, sem redesenhar. Cada vista é uma faixa de camadas; são duas faixas por ilha, e a que sai some desfocada enquanto a outra entra.
- **O agente é uma segunda ilha, ao lado.** A janela de entrada é recortada nas duas, e o clique no vão entre elas vai para quem está embaixo.
- **Só o necessário fica à vista.** Pausar, fechar, o "…" do menu e a dica do atalho aparecem com o ponteiro em cima.
- **O menu tem páginas** (menu, dados, escolha da IA) e se fecha sozinho: 0,9 s depois que o ponteiro sai, ou 8 s parado.
- **"Tentar de novo" num erro** repete o pedido ou a conexão.
- **O cursor do campo é um desenho nosso** dado ao Windows (`CreateCaret`). Ele inverte cores: o desenho já desconta a cor-chave do campo.
- **O leitor de tela segue a ilha enquanto ela muda de tamanho**, com o relógio do campo. Antes, nas vistas sem campo, as caixas paravam no tamanho antigo.
- **O programa não leva mais o nome das pastas deste PC.** `empacotar.ps1` troca os caminhos na compilação e recusa um `Noclip.exe` que ainda tenha algum.
- **Não provado:** ponteiro, teclado e foco de verdade; barra de tarefas no topo; escala diferente em cada monitor.
