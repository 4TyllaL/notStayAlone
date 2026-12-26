//! Idioma da interface: português (o texto no código) ou inglês (a tabela `EN`).
//!
//! Os textos ficam escritos em português no próprio código, dentro de `tr("...")`;
//! em inglês, `tr` troca pela tradução da tabela. Um teste confere que todo
//! `tr("...")` do código tem tradução — texto novo sem tradução quebra o build.

use std::sync::atomic::{AtomicBool, Ordering};

use crate::config::Language;

static ENGLISH: AtomicBool = AtomicBool::new(false);

/// Escolhe o idioma ("Igual ao Windows" segue o idioma da interface do Windows).
pub fn set(language: Language) {
    let english = match language {
        Language::Portuguese => false,
        Language::English => true,
        Language::Auto => !windows_is_portuguese(),
    };
    ENGLISH.store(english, Ordering::Relaxed);
}

pub fn is_english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

fn windows_is_portuguese() -> bool {
    const LANG_PORTUGUESE: u16 = 0x16;
    let id = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
    id & 0x3ff == LANG_PORTUGUESE
}

/// O texto no idioma atual.
pub fn tr(pt: &'static str) -> &'static str {
    if !is_english() {
        return pt;
    }
    EN.iter().find(|(p, _)| *p == pt).map_or(pt, |(_, en)| en)
}

/// Troca cada `{}` de `template` pelo próximo de `args`.
pub fn fill(template: &str, args: &[&dyn std::fmt::Display]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut args = args.iter();
    let mut rest = template;
    while let Some(i) = rest.find("{}") {
        out += &rest[..i];
        if let Some(arg) = args.next() {
            out += &arg.to_string();
        }
        rest = &rest[i + 2..];
    }
    out + rest
}

/// (português, inglês).
const EN: &[(&str, &str)] = &[
    ("Geral", "General"),
    ("Lembretes", "Reminders"),
    ("Conversa", "Chat"),
    ("Criar mascote", "Make a mascot"),
    ("Galeria", "Gallery"),
    ("Desempenho", "Performance"),
    ("Humor do mascote", "Mascot's mood"),
    (
        "Com o processador ou a memória lá em cima por um tempo, ele fica agitado: sua e anda de um lado para o outro.",
        "When the CPU or memory stays maxed out for a while, it gets restless: it sweats and paces back and forth.",
    ),
    ("Ficar agitado", "Get restless"),
    ("Nunca", "Never"),
    ("Só com o PC muito pesado", "Only when the PC is really heavy"),
    ("Com o PC pesado", "When the PC is heavy"),
    ("Sensível (fica agitado fácil)", "Sensitive (gets restless easily)"),
    ("Agora: processador em {}% · memória em {}%", "Now: CPU at {}% · memory at {}%"),
    ("Agora: memória em {}%", "Now: memory at {}%"),
    (
        "Ele olha só o total do PC, a cada 6 segundos: quase nada de processador.",
        "It only reads the PC's totals, every 6 seconds: next to no CPU.",
    ),
    ("Aliviar o PC", "Lighten the PC"),
    ("Com o PC pesado, sugerir o que fechar", "When the PC is heavy, suggest what to close"),
    (
        "Dê um petisco a ele (ou clique no balão) e ele mostra os 3 programas seus que mais pesam. Você escolhe: fechar, como clicar no X (o programa ainda pode perguntar se quer salvar), ou deixar com menos prioridade.",
        "Give it a treat (or click the bubble) and it shows your 3 heaviest programs. You choose: close, like clicking the X (the program can still ask to save), or lower its priority.",
    ),
    (
        "Nada é fechado sem você escolher. Programas do Windows, de outros usuários ou sem janela nunca aparecem.",
        "Nothing is closed unless you choose it. Windows programs, other users' programs and programs without a window never show up.",
    ),
    ("(Me dá um petisco que eu ajudo!)", "(Give me a treat and I'll help!)"),
    ("Nhac! Energia! Deixa eu ver o que está pesando...", "Nom! Energy! Let me see what's weighing the PC down..."),
    (
        "Não achei nenhum programa seu pesando. Deve ser o próprio Windows trabalhando.",
        "None of your programs look heavy. It must be Windows itself working.",
    ),
    ("O que está pesando agora:", "What's heavy right now:"),
    ("Fechar (como clicar no X)", "Close (like clicking the X)"),
    ("Deixar mais leve (menos prioridade)", "Make it lighter (lower priority)"),
    ("Deixa quieto", "Leave it"),
    ("{} — {} de memória · {}% do processador", "{} — {} of memory · {}% CPU"),
    (
        "Não consegui mexer em {} (é protegido ou roda como administrador).",
        "I couldn't touch {} (it's protected or runs as administrator).",
    ),
    (
        "Nhac! Pedi para {} fechar. Se ele perguntar algo, é com você!",
        "Nom! I asked {} to close. If it asks you anything, that's up to you!",
    ),
    ("Pronto! {} agora roda com menos prioridade.", "Done! {} now runs at a lower priority."),
    ("Devagar", "Slow"),
    ("Normal", "Normal"),
    ("Rápido", "Fast"),
    ("Muito rápido", "Very fast"),
    ("Gemini (Google) — recomendado", "Gemini (Google) — recommended"),
    ("Ollama (roda no seu PC, sem chave)", "Ollama (runs on your PC, no key)"),
    ("Configurações — !StayAlone", "Settings — !StayAlone"),
    ("Seu mascote", "Your mascot"),
    ("Mascote", "Mascot"),
    ("Abrir pasta", "Open folder"),
    ("Amigo na tela", "Buddy on screen"),
    ("Tamanho", "Size"),
    ("Velocidade ao andar", "Walking speed"),
    ("Comportamento", "Behavior"),
    ("Considerar ausente após", "Consider me away after"),
    ("min sem usar o PC", "min without using the PC"),
    ("Seu aniversário", "Your birthday"),
    ("o mascote comemora com você", "your mascot celebrates with you"),
    ("Iniciar junto com o Windows", "Start with Windows"),
    ("Ficar quieto em reuniões (Teams, Zoom, Webex...)", "Stay quiet in meetings (Teams, Zoom, Webex...)"),
    ("Ele olha só o nome do programa aberto, nunca o que está na tela.", "It only looks at the name of the open program, never at what's on screen."),
    ("Aparência", "Appearance"),
    ("Tema", "Theme"),
    ("Idioma", "Language"),
    ("Seus lembretes", "Your reminders"),
    ("Marque para ativar. Eles contam só o tempo em que você está usando o PC.", "Check to turn on. They only count the time you're using the PC."),
    ("Lembrete", "Reminder"),
    ("A cada", "Every"),
    ("Texto", "Text"),
    ("Ex.: Conferir o e-mail", "E.g.: Check email"),
    ("a cada", "every"),
    ("Adicionar", "Add"),
    ("Salvar alteração", "Save change"),
    ("Remover", "Remove"),
    ("Conversar com o mascote", "Chat with your mascot"),
    ("Serviços no padrão da API da OpenAI. Sem chave, nada sai do seu PC.", "Services using the OpenAI API format. Without a key, nothing leaves your PC."),
    ("Serviço", "Service"),
    ("Endereço da API", "API address"),
    ("Modelo", "Model"),
    ("Nome da chave", "Key name"),
    ("Chave da API", "API key"),
    ("Colar a chave", "Paste the key"),
    ("cole aqui para salvar", "paste here to save"),
    ("Remover chave", "Remove key"),
    ("Criar chave", "Get a key"),
    ("Fica no Gerenciador de Credenciais do Windows, protegida pela sua conta, e só vai por HTTPS ao serviço escolhido.", "It stays in Windows Credential Manager, protected by your account, and only goes over HTTPS to the chosen service."),
    ("Testar conversa", "Test chat"),
    ("Memória", "Memory"),
    ("Lembrar do que eu contar na conversa (fica só neste PC)", "Remember what I tell it in chat (stays on this PC)"),
    ("Ver e editar", "View and edit"),
    ("Esquecer tudo", "Forget everything"),
    ("Clique pinta • botão direito apaga • duplo clique troca a cor • ponto branco: olhos. Teclado: setas, Espaço, Delete, 0–9.", "Click paints • right button erases • double-click changes a color • white dot: eyes. Keyboard: arrows, Space, Delete, 0–9."),
    ("Nome", "Name"),
    ("Quem é (personalidade)", "Who it is (personality)"),
    ("Ex.: um polvo roxo curioso", "E.g.: a curious purple octopus"),
    ("Começar a partir de", "Start from"),
    ("Limpar", "Clear"),
    ("Espelhar", "Mirror"),
    ("Salvar e usar", "Save and use"),
    ("Pose que você está desenhando", "Pose you're drawing"),
    ("Poses em branco são criadas sozinhas a partir da pose parada (piscar, dormir, andar, pular).", "Blank poses are made automatically from the standing pose (blink, sleep, walk, jump)."),
    ("Ou peça para a IA desenhar", "Or ask the AI to draw it"),
    ("Ex.: um polvo roxo de chapéu de marinheiro", "E.g.: a purple octopus in a sailor hat"),
    ("Criar com IA", "Create with AI"),
    ("Plugins instalados", "Installed plugins"),
    ("Programas que dão novos poderes ao mascote. Plugins novos chegam desligados: ligue só os de quem você confia.", "Programs that give your mascot new powers. New plugins arrive turned off: only turn on the ones you trust."),
    ("Tipo", "Type"),
    ("Situação", "Status"),
    ("Testar", "Test"),
    ("Abrir pasta de plugins", "Open plugins folder"),
    ("Atualizar lista", "Refresh list"),
    ("Crie o seu com um .exe ou um script PowerShell: veja o LEIA-ME.txt e o exemplo \"Curiosidades\" na pasta de plugins.", "Make your own with an .exe or a PowerShell script: see LEIA-ME.txt and the \"Curiosidades\" example in the plugins folder."),
    ("Mascotes da comunidade", "Community mascots"),
    ("Feitos pela comunidade: só desenho e falas, nada que rode no seu PC. Conferidos (SHA-256) antes de instalar.", "Made by the community: just drawings and lines, nothing that runs on your PC. Checked (SHA-256) before installing."),
    ("Autor", "Author"),
    ("Instalar", "Install"),
    ("Salvar", "Save"),
    ("Cancelar", "Cancel"),
    ("Buscando a galeria...", "Loading the gallery..."),
    ("Selecione um item para ver o que ele faz.", "Select an item to see what it does."),
    ("Nenhum", "None"),
    ("Igual ao Windows", "Same as Windows"),
    ("Claro", "Light"),
    ("Escuro", "Dark"),
    ("Personalizado", "Custom"),
    ("Ele (o mascote)", "He"),
    ("Ela (a mascote)", "She"),
    ("Desenho em branco", "Blank drawing"),
    ("Intervalo", "Interval"),
    ("Escreva o texto do lembrete.", "Write the reminder text."),
    ("Este serviço não usa chave.", "This service doesn't use a key."),
    ("Use só letras, números e _ no nome.", "Use only letters, numbers and _ in the name."),
    ("✓ Chave salva.", "✓ Key saved."),
    ("Nenhuma chave salva ainda.", "No key saved yet."),
    ("O endereço da API precisa começar com https://\n(http:// só para serviços no seu próprio PC, como o Ollama).", "The API address must start with https://\n(http:// only for services on your own PC, like Ollama)."),
    ("O nome da chave só pode ter letras, números e _ (ex.: GEMINI_API_KEY).", "The key name can only have letters, numbers and _ (e.g. GEMINI_API_KEY)."),
    ("Testando...", "Testing..."),
    ("ligado", "on"),
    ("desligado", "off"),
    ("arquivo mudou", "file changed"),
    ("falta o arquivo", "file missing"),
    ("Selecione um plugin para ver os detalhes.", "Select a plugin to see the details."),
    ("\nO arquivo mudou depois que você ligou: marque de novo só se confiar na nova versão.", "\nThe file changed after you turned it on: check it again only if you trust the new version."),
    ("\nO arquivo do plugin não está mais na pasta.", "\nThe plugin file is no longer in the folder."),
    ("Não consegui ler o arquivo do plugin.", "I couldn't read the plugin file."),
    ("Ligue o plugin para testar.", "Turn the plugin on to test it."),
    ("Descreva o mascote que você quer (ex.: um polvo roxo de chapéu).", "Describe the mascot you want (e.g. a purple octopus in a hat)."),
    ("Desenhando... isso pode levar alguns segundos.", "Drawing... this may take a few seconds."),
    ("Dê um nome para o seu mascote.", "Give your mascot a name."),
    ("Desenhe alguma coisa primeiro (ou comece a partir de um mascote).", "Draw something first (or start from a mascot)."),
    ("Pronto! Ajuste o desenho se quiser e clique em Salvar e usar.", "Done! Tweak the drawing if you like and click Save and use."),
    ("✓ Rodou, mas não tinha nada para falar desta vez.", "✓ It ran, but had nothing to say this time."),
    ("Instalado! Escolha o mascote na página Geral (ou no painel).", "Installed! Pick the mascot in the General page (or in the panel)."),
    ("Ainda não lembra de nada.", "Doesn't remember anything yet."),
    ("Lembra de 1 coisa.", "Remembers 1 thing."),
    ("Esquecer tudo o que o mascote lembra de você?", "Forget everything your mascot remembers about you?"),
    ("Tempo para considerar ausente", "Time to consider you away"),
    ("Aniversário: use dia/mês, por exemplo 25/12.", "Birthday: use day/month, for example 25/12."),
    ("Configurações", "Settings"),
    ("Sobre", "About"),
    ("Sobre · v{}", "About · v{}"),
    ("Um mascote em pixel art que faz companhia na área de trabalho: lembra de beber água e fazer pausas, conversa com você e fica levinho, feito direto na API do Windows.", "A pixel-art pet that keeps you company on your desktop: it reminds you to drink water and take breaks, chats with you and stays light, built straight on the Windows API."),
    ("Versão", "Version"),
    ("Lançada em", "Released on"),
    ("Licença", "License"),
    ("Meus projetos", "My projects"),
    ("Página no GitHub", "GitHub page"),
    ("Baixar versão nova", "Get new version"),
    ("Instalando \"{}\"...", "Installing \"{}\"..."),
    ("{}: use um número entre {} e {}.", "{}: use a number between {} and {}."),
    ("Dá para ter até {} lembretes seus.", "You can have up to {} reminders of your own."),
    ("✓ Usando a variável de ambiente {}.", "✓ Using the environment variable {}."),
    ("Não salvei a chave: {}", "I didn't save the key: {}"),
    ("  •  fala a cada {} min", "  •  speaks every {} min"),
    ("Arquivo:", "File:"),
    ("O arquivo do plugin \"{}\" não está mais na pasta.", "The file of plugin \"{}\" is no longer in the folder."),
    ("Não precisa", "Not needed"),
    ("Guardada no Windows", "Stored in Windows"),
    ("Em variável de ambiente", "In an environment variable"),
    ("Nenhuma", "None"),
    ("Nenhum ligado", "None on"),
    ("{} ligado(s), isolados", "{} on, isolated"),
    ("{} com pastas", "{} with folders"),
    ("Sem telemetria: só as conexões acima usam a rede.", "No telemetry: only the connections above use the network."),
    ("Isolado do resto do seu PC", "Isolated from the rest of your PC"),
    ("Usa a internet", "Uses the internet"),
    ("Sem internet", "No internet"),
    ("Só ligue se confiar em quem fez · SHA-256 {}…{}", "Only turn it on if you trust who made it · SHA-256 {}…{}"),
    ("Ligar \"{}\"?", "Turn on \"{}\"?"),
    ("Ligar", "Turn on"),
    ("Lê: {}", "Reads: {}"),
    ("{} com internet", "{} with internet"),
    ("Lê e grava: {}", "Reads and writes: {}"),
    ("O plugin \"{}\" pede uma pasta que o !StayAlone não libera: {}", "The plugin \"{}\" asks for a folder !StayAlone won't open: {}"),
    (" (grava)", " (writes)"),
    ("Pede internet.", "Asks for internet."),
    ("Isolado (sandbox), com acesso a: {}. {}", "Isolated (sandbox), with access to: {}. {}"),
    ("não achei a pasta {}", "couldn't find the folder {}"),
    ("\"{}\": use um caminho completo (C:\\...) ou comece por Documentos, Downloads, Área de Trabalho, Imagens, Músicas ou Vídeos", "\"{}\": use a full path (C:\\...) or start with Documents, Downloads, Desktop, Pictures, Music or Videos"),
    ("a pasta {} não existe", "the folder {} doesn't exist"),
    ("{} não é uma pasta", "{} isn't a folder"),
    ("pastas de rede não podem ser liberadas", "network folders can't be opened to plugins"),
    ("é a raiz de um disco", "it's the root of a drive"),
    ("é a sua pasta de usuário inteira (ou fica acima dela)", "it's your whole user folder (or above it)"),
    ("é uma pasta do Windows, de programas ou de configurações de apps", "it's a Windows, program or app-settings folder"),
    ("é uma pasta oculta de configurações (como .ssh)", "it's a hidden settings folder (like .ssh)"),
    ("Agora não", "Not now"),
    ("Sem internet.", "No internet."),
    ("Isolado (sandbox): não alcança seus arquivos. Pede internet.", "Isolated (sandbox): can't reach your files. Asks for internet."),
    ("Isolado (sandbox): não alcança seus arquivos nem a internet.", "Isolated (sandbox): can't reach your files or the internet."),
    ("Parte do próprio !StayAlone.", "Part of !StayAlone itself."),
    ("Testando \"{}\"...", "Testing \"{}\"..."),
    ("Não consegui abrir esse mascote.\n\n{}", "I couldn't open this mascot.\n\n{}"),
    ("Já existe um mascote chamado \"{}\". Substituir?", "There's already a mascot called \"{}\". Replace it?"),
    ("Não consegui salvar o mascote.\n\n{}", "I couldn't save the mascot.\n\n{}"),
    ("Salvo! A {} já está na sua área de trabalho.", "Saved! {} is on your desktop now."),
    ("Salvo! O {} já está na sua área de trabalho.", "Saved! {} is on your desktop now."),
    ("✓ Funcionou! \"{}\"", "✓ It works! \"{}\""),
    ("Não deu: {}", "That didn't work: {}"),
    ("✓ Respondeu: {}", "✓ Answered: {}"),
    ("{} mascotes na galeria.", "{} mascots in the gallery."),
    ("Não consegui abrir a galeria: {}", "I couldn't open the gallery: {}"),
    ("Não instalei: {}", "Not installed: {}"),
    ("Lembra de {} coisas.", "Remembers {} things."),
    ("Responda em uma frase curta, em português.", "Answer in one short sentence, in English."),
    ("Diga oi!", "Say hi!"),
    ("1 ligado", "1 on"),
    ("1 pausa", "1 break"),
    ("1 vez", "1 glass of water"),
    ("Abrir junto com o Windows", "Open with Windows"),
    ("Alongar", "Stretch"),
    ("Andando", "Walking"),
    ("Anotado!", "Noted!"),
    ("a pasta ou o disco não tem permissões", "the folder or drive has no permissions"),
    ("o Windows a libera para todos os apps isolados", "Windows opens it to every sandboxed app"),
    ("uma pasta acima que você liberou continua dando acesso", "a parent folder you approved still grants access"),
    ("não consegui conferir se outra permissão abre a pasta: {}", "couldn't check whether another permission opens the folder: {}"),
    ("{}: {} pode continuar acessível a ele ({}).", "{}: {} may still be accessible to it ({})."),
    ("o acesso à pasta mudou e o plugin foi parado", "folder access changed and the plugin was stopped"),
    ("o plugin continua rodando", "the plugin is still running"),
    ("⚠ Não sei se sobrou acesso a pastas: {}", "⚠ I can't tell whether folder access is left over: {}"),
    ("⚠ Pode ter sobrado acesso a pastas:", "⚠ Folder access may be left over:"),
    (" (plugin removido)", " (plugin removed)"),
    ("Retirar sobras", "Remove leftovers"),
    (
        "Tentando retirar. Se algo continuar, aviso; use \"Atualizar lista\" para conferir.",
        "Removing it. If anything remains I'll tell you; use \"Refresh list\" to check.",
    ),
    (
        "{}: era para só ler {}, mas pode continuar podendo gravar ({}). Vou tentar de novo na próxima vez que o app abrir.",
        "{}: it was meant to only read {}, but may still be able to write ({}). I'll try again the next time the app opens.",
    ),
    ("não consegui anotar o acesso", "couldn't record the access"),
    ("As configurações foram salvas.", "The settings were saved."),
    ("Ainda estou pensando na anterior...", "Still thinking about the last one..."),
    ("Não consegui responder. Clique para ver o motivo.", "I couldn't answer. Click to see why."),
    ("A resposta chegou. Clique para ver.", "The answer is here. Click to see it."),
    ("pensando…", "thinking…"),
    ("não achei a pasta", "I couldn't find the folder"),
    ("o Windows recusou: {}", "Windows refused: {}"),
    ("não consegui conferir: {}", "I couldn't check: {}"),
    ("ainda herda de uma pasta acima", "it is still inherited from a parent folder"),
    ("a permissão continua lá", "the permission is still there"),
    ("{}: o acesso a {} pode continuar ({}). Vou tentar de novo na próxima vez que o app abrir.", "{}: access to {} may still exist ({}). I'll try again next time the app opens."),
    ("{}: não consegui liberar a pasta {}: {}", "{}: I couldn't open up the folder {}: {}"),
    ("o acesso a esta pasta foi retirado", "access to this folder was removed"),
    ("⚠ O acesso a {} pode continuar.", "⚠ Access to {} may still exist."),
    ("Não salvei as configurações; continuam valendo as anteriores.\n\n{}", "I didn't save the settings; the previous ones still apply.\n\n{}"),
    ("Não salvei a conversa; continua valendo a anterior.\n\n{}", "I didn't save the chat settings; the previous ones still apply.\n\n{}"),
    ("A chave nova já foi guardada.", "The new key has already been saved."),
    ("Já a conversa (serviço, modelo e chave) foi salva.", "The chat settings (service, model and key) were saved, though."),
    ("A memória está desligada: não guardei isso.", "Memory is off: I didn't save that."),
    ("Não guardei isso na memória (parece dado sensível).", "I didn't save that to memory (it looks sensitive)."),
    ("Parte não foi guardada (parece dado sensível).", "Part of it wasn't saved (it looks sensitive)."),
    ("Não consegui guardar isso na memória.", "I couldn't save that to memory."),
    ("Não guardei: o arquivo da memória não pode ser usado.", "Not saved: the memory file can't be used."),
    ("Não guardei nada desta vez.", "I didn't save anything this time."),
    ("Avisos", "Notices"),
    ("Beber água", "Drink water"),
    ("Bebi água", "Drank water"),
    ("Bem-vindo — !StayAlone", "Welcome — !StayAlone"),
    ("Bolinha", "Ball"),
    ("Cole a chave aqui", "Paste the key here"),
    ("Comendo", "Eating"),
    ("Começar!", "Let's go!"),
    ("Conversa com IA (nativo)", "AI chat (built-in)"),
    ("Conversar", "Chat"),
    ("Criar uma chave grátis", "Get a free key"),
    ("Descansar os olhos", "Rest your eyes"),
    ("Dica: clique no mascote para fazer carinho, arraste para carregar e use o botão direito para abrir o painel.", "Tip: click the mascot to pet it, drag to carry it and right-click to open the panel."),
    ("Diga algo para a {}...", "Say something to {}..."),
    ("Diga algo para o {}...", "Say something to {}..."),
    ("Dormindo", "Sleeping"),
    ("Dá para trocar depois pelo painel (botão direito no mascote).", "You can switch later in the panel (right-click the mascot)."),
    ("Ela fica no Gerenciador de Credenciais do Windows, nunca em arquivo. Pode pular: dá para fazer isso depois em Configurações → Conversa.", "It stays in Windows Credential Manager, never in a file. You can skip this and do it later in Settings → Chat."),
    ("Esconder o mascote", "Hide the mascot"),
    ("Extra pequeno", "Extra small"),
    ("Feliz", "Happy"),
    ("Foco", "Focus"),
    ("G", "L"),
    ("Grande", "Large"),
    ("Guardar", "Put away"),
    ("Hmm, não consegui responder: {}", "Hmm, I couldn't answer: {}"),
    ("Hoje: {juntos} juntos · {pausas}", "Today: {juntos} together · {pausas}"),
    ("Lembrar de alongar (a cada 60 min)", "Remind me to stretch (every 60 min)"),
    ("Lembrar de beber água (a cada 45 min)", "Remind me to drink water (every 45 min)"),
    ("Lembrar de descansar os olhos (a cada 20 min)", "Remind me to rest my eyes (every 20 min)"),
    ("Mascote da IA", "AI mascot"),
    ("Médio", "Medium"),
    ("Não consegui carregar '{}'.\n\n{}", "I couldn't load '{}'.\n\n{}"),
    ("Não consegui carregar o mascote '{}', usando o padrão.\n\n{}", "I couldn't load the mascot '{}', using the default one.\n\n{}"),
    ("P", "S"),
    ("Para conversar comigo, ligue um plugin de conversa em Configurações → Plugins.", "To chat with me, turn on a chat plugin in Settings → Plugins."),
    ("Parado (a base)", "Standing (the base)"),
    ("Parar", "Stop"),
    ("Pequeno", "Small"),
    ("Petisco", "Snack"),
    ("Próximo", "Next"),
    ("Responde com a IA escolhida na aba Conversa (Gemini, OpenAI, Ollama...).", "Answers with the AI chosen in the Chat tab (Gemini, OpenAI, Ollama...)."),
    ("Resumo do dia", "Today's summary"),
    ("Sair", "Quit"),
    ("Silenciar por 1 hora", "Mute for 1 hour"),
    ("Voltar", "Back"),
    ("a IA não mandou um desenho válido. Tente de novo ou descreva de outro jeito.", "the AI didn't send a valid drawing. Try again or describe it another way."),
    ("a chave da API foi recusada — confira em Configurações → Conversa.", "the API key was refused — check it in Settings → Chat."),
    ("a chave da API tem caracteres inválidos — cole de novo em Configurações → Conversa.", "the API key has invalid characters — paste it again in Settings → Chat."),
    ("a conversa não veio em UTF-8.", "the chat didn't come in UTF-8."),
    ("a conversa veio grande demais.", "the chat was too big."),
    ("a galeria respondeu HTTP {}", "the gallery answered HTTP {}"),
    ("a resposta do servidor veio grande demais.", "the server's answer was too big."),
    ("api_key_env inválido no chat.ini (use letras, números e _).", "invalid api_key_env in chat.ini (use letters, numbers and _)."),
    ("chat.ini sem api_base ou model.", "chat.ini has no api_base or model."),
    ("cole a chave aqui (opcional)", "paste the key here (optional)"),
    ("demorou demais e foi encerrado.", "took too long and was stopped."),
    ("downloads só por https://", "downloads only over https://"),
    ("endereço inválido", "invalid address"),
    ("erro de rede {}.", "network error {}."),
    ("erro no servidor", "server error"),
    ("esse item não está mais na galeria", "this item is no longer in the gallery"),
    ("falha na conexão segura (HTTPS): certificado ou protocolo recusado.", "secure connection (HTTPS) failed: certificate or protocol refused."),
    ("isso não parece uma chave de API (sem espaços, de 8 a 512 caracteres).", "this doesn't look like an API key (no spaces, 8 to 512 characters)."),
    ("muitas mensagens seguidas (limite da API). Tenta daqui a pouco!", "too many messages in a row (API limit). Try again in a bit!"),
    ("nenhum hoje", "none today"),
    ("nenhum ligado", "none on"),
    ("nenhuma pausa", "no breaks"),
    ("nenhuma vez", "no water"),
    ("não consegui abrir o programa ({})", "I couldn't open the program ({})"),
    ("não consegui baixar {} (HTTP {})", "I couldn't download {} (HTTP {})"),
    ("não encontrei o WinHTTP do Windows.", "I couldn't find Windows' WinHTTP."),
    ("não li a conversa: {}", "I couldn't read the chat: {}"),
    ("o Windows não deixou guardar a chave.", "Windows didn't let me save the key."),
    ("Não consegui remover a chave salva.", "I couldn't remove the saved key."),
    ("Não consegui remover a chave salva {} (erro {}). Tente de novo; se continuar, confira o Gerenciador de Credenciais do Windows.", "I couldn't remove the saved key {} (error {}). Try again; if the problem persists, check Windows Credential Manager."),
    ("modo de teste: as chaves reais estão desativadas.", "test mode: real keys are turned off."),
    ("Não consegui usar o arquivo {}: {}.\nEle continua como está e não será alterado. Corrija-o (ou tire-o da pasta) e abra o app de novo.", "I couldn't use the file {}: {}.\nIt stays as it is and won't be changed. Fix it (or move it out of the folder) and open the app again."),
    ("o Windows não deixou ler ({})", "Windows didn't let me read it ({})"),
    ("é grande demais (passa de 256 KB)", "it is too big (over 256 KB)"),
    ("não está em UTF-8 (no Bloco de Notas: Salvar como → UTF-8)", "it is not UTF-8 (in Notepad: Save as → UTF-8)"),
    ("ele não pôde ser lido antes", "it couldn't be read earlier"),
    ("não entendi a linha {}", "I didn't understand line {}"),
    ("Não consegui salvar o histórico e o carinho. As mudanças desta sessão podem se perder ao fechar o app.\n\n{}", "I couldn't save your history and affection. Changes from this session may be lost when you close the app.\n\n{}"),
    ("Não entendi a linha {} de permissoes.ini. O arquivo foi preservado e novas liberações estão bloqueadas. Não o apague: ele registra acessos que ainda podem existir. Corrija a linha e tente de novo.", "I couldn't understand line {} in permissoes.ini. The file was preserved and new folder grants are blocked. Do not delete it: it records access that may still exist. Correct the line and try again."),
    ("a linha {} passa do limite ({} fatos de até {} letras)", "line {} is over the limit ({} facts of up to {} characters)"),
    ("A conversa e a chave não foram salvas.", "The chat settings and the key were not saved."),
    ("Não consegui ler a memória.", "I couldn't read the memory."),
    ("No último encerramento:\n\n{}", "During the last shutdown:\n\n{}"),
    ("Não consegui ler os avisos em {}. O arquivo foi preservado.", "I couldn't read the warnings in {}. The file was preserved."),
    ("Não consegui confirmar a exibição dos avisos. Eles podem reaparecer na próxima abertura.\n\n{}", "I couldn't acknowledge the displayed warnings. They may appear again next time.\n\n{}"),
    ("Não consegui guardar os avisos para a próxima abertura.\n\n{}", "I couldn't save the warnings for next time.\n\n{}"),
    ("pasta de dados indisponível (%APPDATA%)", "data folder unavailable (%APPDATA%)"),
    ("os avisos passam do limite de 128 mensagens ou 256 KB", "the warnings exceed the limit of 128 messages or 256 KB"),
    ("há um aviso vazio ou com caractere inválido", "a warning is empty or contains an invalid character"),
    ("Não consegui apagar a memória.", "I couldn't delete the memory."),
    ("Não consegui apagar a memória: a pasta de dados está indisponível (%APPDATA%). Verifique a pasta e tente de novo.", "I couldn't delete the memory: the data folder is unavailable (%APPDATA%). Check the folder and try again."),
    ("Não consegui apagar a memória em {}.\nFeche programas que estejam usando o arquivo, confira o acesso à pasta e tente de novo.\n\n{}", "I couldn't delete the memory at {}.\nClose programs using the file, check access to the folder and try again.\n\n{}"),
    ("Segurança e privacidade", "Security and privacy"),
    ("não consegui preparar o isolamento do programa", "couldn't set up the program's confinement"),
    ("Conexões", "Connections"),
    ("Iniciar com o Windows", "Start with Windows"),
    ("não consegui ler", "couldn't read it"),
    ("Proteções", "Protections"),
    ("SHA-256", "SHA-256"),
    ("não consegui liberar a pasta {}: {}", "couldn't open the folder {}: {}"),
    ("Commit", "Commit"),
    ("{} (sem {})", "{} (no {})"),
    ("IA ({})", "AI ({})"),
    ("sim", "yes"),
    ("não", "no"),
    ("o endereço precisa começar com https://", "the address must start with https://"),
    ("o modelo não respondeu nada (talvez max_tokens baixo demais).", "the model didn't answer anything (maybe max_tokens is too low)."),
    ("o nome da chave só pode ter letras, números e _.", "the key name can only have letters, numbers and _."),
    ("o programa falhou", "the program failed"),
    ("o servidor demorou demais para responder.", "the server took too long to answer."),
    ("por segurança, http:// só é aceito para serviços no seu PC (use https://).", "for safety, http:// is only accepted for services on your PC (use https://)."),
    ("porta inválida no endereço", "invalid port in the address"),
    ("resposta inesperada do servidor (HTTP {})", "unexpected answer from the server (HTTP {})"),
    ("sem conexão com a internet (ou com o servidor).", "no connection to the internet (or to the server)."),
    ("sem pasta de dados", "no data folder"),
    ("um mascote fofinho", "a cute little mascot"),
    ("{} hoje", "{} today"),
    ("{} inválido, usando o padrão.\n\n{}", "{} is invalid, using the default.\n\n{}"),
    ("{} ligados", "{} on"),
    ("{} não confere com o índice (SHA-256)", "{} doesn't match the index (SHA-256)"),
    ("{} pausas", "{} breaks"),
    ("{} vezes", "{} glasses of water"),
    ("índice inválido", "invalid index"),
    ("o arquivo do plugin mudou e ele foi pausado. Ligue de novo em Configurações → Plugins se confiar na nova versão.", "the plugin file changed and it was paused. Turn it on again in Settings → Plugins if you trust the new version."),
    ("Oi! Eu sou o !StayAlone", "Hi! I'm !StayAlone"),
    ("Um mascote que te faz companhia enquanto você usa o PC. Escolha quem vai morar na sua área de trabalho:", "A mascot that keeps you company while you use your PC. Choose who's going to live on your desktop:"),
    ("Como eu posso ajudar", "How I can help"),
    ("Lembretes gentis, contados só enquanto você usa o PC. Dá para mudar tudo depois nas Configurações.", "Gentle reminders, counted only while you use the PC. You can change everything later in Settings."),
    ("Quer conversar comigo?", "Want to chat with me?"),
    ("Opcional: com uma chave gratuita do Google Gemini você conversa com o mascote e ele até desenha mascotes novos.", "Optional: with a free Google Gemini key you can chat with your mascot, and it can even draw new mascots."),
    ("falta a chave da API: cole em Configurações → Conversa.", "the API key is missing: paste it in Settings → Chat."),
    ("Meu mascote", "My mascot"),
    ("um mascote fofinho feito à mão", "a cute handmade mascot"),
    ("mascote não encontrado", "mascot not found"),
    ("mascot.txt não abriu (ou passa de 256 KB)", "mascot.txt didn't open (or is over 256 KB)"),
    ("não encontrado", "not found"),
    ("É", "Pronoun"),
    ("(Clique e eu te guio!)", "(Click me and I'll guide you!)"),
    ("Acessórios de época (Natal, Halloween, aniversário...)", "Seasonal accessories (Christmas, Halloween, birthday...)"),
    ("Ctrl+Alt+M abre a conversa de qualquer lugar", "Ctrl+Alt+M opens the chat from anywhere"),
    ("Durante o foco, os lembretes esperam a pausa", "During focus, reminders wait for the break"),
    ("Foco (pomodoro)", "Focus (pomodoro)"),
    ("Meta de água", "Water goal"),
    ("Pausa do foco", "Focus break"),
    ("copos por dia (0 = sem meta)", "glasses a day (0 = no goal)"),
    ("min, pausa de", "min, break of"),
    ("Água e foco", "Water and focus"),
    ("Olhe para algo bem longe, pela janela se der... {}", "Look at something far away, out the window if you can... {}"),
    ("Agora pisque devagar, várias vezes... {}", "Now blink slowly, a few times... {}"),
    ("Gire os ombros para trás, devagar... {}", "Roll your shoulders back, slowly... {}"),
    ("Incline a cabeça para a direita... {}", "Tilt your head to the right... {}"),
    ("Agora para a esquerda... {}", "Now to the left... {}"),
    ("Estique os braços para cima, bem alto! {}", "Stretch your arms up, nice and high! {}"),
    ("{} não é UTF-8 válido", "{} is not valid UTF-8"),
    ("acesso negado", "access denied"),
    ("arquivo em uso por outro processo", "file in use by another process"),
    ("parâmetro inválido ao substituir arquivo", "invalid parameter while replacing the file"),
    ("falha ao substituir arquivo", "could not replace the file"),
    ("{} (erro {}): {}", "{} (error {}): {}"),
    ("não consegui criar arquivo temporário ({})", "could not create a temporary file ({})"),
    ("não consegui gravar arquivo ({})", "could not write the file ({})"),
    ("não consegui criar pasta de dados ({})", "could not create the data folder ({})"),
    ("não consegui ativar o início com o Windows (erro {})", "could not turn on start with Windows (error {})"),
    ("não consegui desativar o início com o Windows (erro {})", "could not turn off start with Windows (error {})"),
    ("não consegui localizar o executável ({})", "could not find the program file ({})"),
    ("{}: arquivo inesperado", "{}: unexpected file"),
    ("• o início junto com o Windows", "• start with Windows"),
    ("• o acesso do plugin {} à pasta {}", "• the {} plugin's access to the folder {}"),
    ("Esta é uma versão de teste: ela não desinstala nada.", "This is a test build: it does not uninstall anything."),
    ("Feche o !StayAlone (ícone na bandeja → Sair) e tente de novo.", "Close !StayAlone (tray icon → Quit) and try again."),
    ("Não há nada para retirar do Windows.", "There is nothing to remove from Windows."),
    ("Retirar do Windows o que o !StayAlone registrou?", "Remove from Windows what !StayAlone registered?"),
    ("Pronto. Agora você pode apagar o programa; se abrir de novo, ele volta a registrar o que precisar.", "Done. You can now delete the program; if you open it again, it registers what it needs again."),
    ("Não consegui retirar tudo:", "Could not remove everything:"),
    ("a chave de API {}", "the API key {}"),
    ("Gerenciador de Credenciais; não vai para a Lixeira", "Credential Manager; it does not go to the Recycle Bin"),
    ("a memória do mascote", "the mascot's memory"),
    ("os mascotes criados ou baixados", "the mascots you made or downloaded"),
    ("os arquivos do plugin {}", "the files of the {} plugin"),
    ("caminho inválido", "invalid path"),
    ("não consegui mandar para a Lixeira (erro {})", "could not move it to the Recycle Bin (error {})"),
    ("Apagar também {}?", "Also delete {}?"),
    ("Seus dados não são apagados sem você escolher: depois eu pergunto um por um. As configurações ficam.", "Your data is not deleted unless you choose it: I will ask about each item next. Settings stay."),
    ("há cópias antigas demais; apague alguns arquivos .bak", "too many old copies; delete some .bak files"),
    ("Restaurar configurações", "Reset settings"),
    ("Guardo uma cópia (.bak) antes", "I keep a copy (.bak) first"),
    ("Lembretes e conversa voltam ao padrão", "Reminders and chat go back to default"),
    ("Restaurar configurações?", "Reset settings?"),
    ("Memória, mascotes, plugins e chaves ficam como estão.", "Memory, mascots, plugins and keys stay as they are."),
    ("O início com o Windows não muda", "Start with Windows is not changed"),
    ("Restaurar", "Reset"),
    ("Não consegui restaurar tudo.\n\n{}", "Could not reset everything.\n\n{}"),
    ("Grade de desenho", "Drawing grid"),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// SA-035: mensagem de erro montada sem `tr` sai em português para quem usa
    /// o app em inglês.
    #[test]
    fn error_messages_go_through_translation() {
        let mut files = Vec::new();
        sources(std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src")), &mut files);
        let mut loose = Vec::new();
        for (file, code) in files.iter().filter(|(f, _)| !f.ends_with("tests.rs") && !f.ends_with("outcomes.rs")) {
            for (n, line) in code.split("#[cfg(test)]\nmod ").next().unwrap_or(code).replace('\r', "").lines().enumerate() {
                let built = line.split("format!(\"").skip(1).map(|rest| rest.split('"').next().unwrap_or(""));
                let arm = line.trim_start().split_once("=> \"").map(|(_, rest)| rest.split('"').next().unwrap_or(""));
                let portuguese = |s: &str| ["não consegui", "arquivo", "(erro ", "acesso negado"].iter().any(|w| s.contains(w));
                if built.chain(arm).any(portuguese) {
                    loose.push(format!("{file}:{}: {}", n + 1, line.trim()));
                }
            }
        }
        assert!(loose.is_empty(), "{}", loose.join("\n"));
    }

    /// Literais dentro de `tr("...")` num trecho de código (sem as partes de teste).
    fn literals(src: &str) -> Vec<String> {
        let code = src.split("#[cfg(test)]").next().unwrap_or(src);
        let mut out = Vec::new();
        let mut rest = code;
        while let Some(i) = rest.find("tr(\"") {
            if rest[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                rest = &rest[i + 4..];
                continue;
            }
            let bytes = &rest.as_bytes()[i + 4..];
            let (mut text, mut j) = (Vec::new(), 0);
            while bytes[j] != b'"' {
                if bytes[j] == b'\\' {
                    j += 1;
                    match bytes[j] {
                        b'n' => text.push(b'\n'),
                        // "\" no fim da linha: continua na próxima, sem os espaços do começo.
                        b'\r' | b'\n' => {
                            while bytes[j + 1].is_ascii_whitespace() {
                                j += 1;
                            }
                        }
                        other => text.push(other),
                    }
                } else {
                    text.push(bytes[j]);
                }
                j += 1;
            }
            out.push(String::from_utf8(text).unwrap());
            rest = &rest[i + 4 + j..];
        }
        out
    }

    fn sources(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("lang.rs") {
                out.push((path.display().to_string(), std::fs::read_to_string(&path).unwrap()));
            }
        }
    }

    #[test]
    fn every_text_has_an_english_translation() {
        let mut files = Vec::new();
        sources(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        let mut missing = Vec::new();
        let mut used = std::collections::HashSet::new();
        for (file, src) in &files {
            for text in literals(src) {
                if !EN.iter().any(|(pt, _)| *pt == text) {
                    missing.push(format!("{file}: {text:?}"));
                }
                used.insert(text);
            }
        }
        assert!(missing.is_empty(), "sem tradução:\n{}", missing.join("\n"));
        // Listas constantes (traduzidas onde são usadas) contam como uso também.
        let quoted = |pt: &str| format!("\"{}\"", pt.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n"));
        let in_code = |pt: &str| files.iter().any(|(_, src)| src.contains(&quoted(pt)));
        let unused: Vec<_> = EN.iter().filter(|(pt, _)| !used.contains(*pt) && !in_code(pt)).map(|(pt, _)| pt).collect();
        assert!(unused.is_empty(), "traduções sem uso: {unused:?}");
    }

    #[test]
    fn translations_keep_the_placeholders() {
        for (pt, en) in EN {
            assert_eq!(pt.matches("{}").count(), en.matches("{}").count(), "{pt}");
            let mut seen = 0;
            for (other, _) in EN {
                seen += (other == pt) as usize;
            }
            assert_eq!(seen, 1, "repetido: {pt}");
        }
    }

    #[test]
    fn fill_replaces_in_order() {
        assert_eq!(fill("{} de {}", &[&1, &"dois"]), "1 de dois");
        assert_eq!(fill("sem nada", &[&1]), "sem nada");
    }
}
