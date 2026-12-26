//! Memória do mascote: fatos curtos que você contou na conversa ("tem prova de
//! cálculo na sexta"), guardados em %APPDATA%\StayAlone\memoria.txt — um por
//! linha, texto puro, para você ler, editar ou apagar quando quiser.
//!
//! A IA marca o que vale lembrar numa linha "LEMBRAR: ..." no fim da resposta;
//! o app tira essa linha do balão, filtra o que parece dado sensível e guarda.

use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::{
    config::{read_user_text, unusable},
    lang::{self, fill, tr},
    win::clean_line,
};

/// Quantos fatos ficam guardados (os mais antigos saem primeiro).
const MAX_FACTS: usize = 30;
const MAX_FACT: usize = 140;
/// Linha do arquivo: o fato mais a data na frente.
const MAX_LINE: usize = 160;
const MARK: &str = "lembrar:";

/// `%APPDATA%\StayAlone\memoria.txt`
pub fn path() -> Option<PathBuf> {
    crate::config::data_dir().map(|d| d.join("memoria.txt"))
}

/// Lembranças para usar no momento (nenhuma, se o arquivo não puder ser lido).
pub fn load() -> Vec<String> {
    try_load().unwrap_or_default()
}

pub fn try_load() -> Result<Vec<String>, String> {
    path().map_or(Ok(Vec::new()), |p| load_from(&p))
}

/// Erro se o arquivo existe e regravar perderia algo dele.
pub fn load_from(path: &Path) -> Result<Vec<String>, String> {
    let text = read_user_text(path)?.unwrap_or_default();
    let mut facts = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let fact = clean_line(line, usize::MAX);
        if fact.is_empty() || fact.starts_with('#') {
            continue;
        }
        if facts.len() == MAX_FACTS || fact.chars().count() > MAX_LINE {
            let reason = fill(tr("a linha {} passa do limite ({} fatos de até {} letras)"), &[&(i + 1), &MAX_FACTS, &MAX_LINE]);
            return Err(unusable(path, &reason));
        }
        facts.push(fact);
    }
    Ok(facts)
}

fn save(path: &Path, facts: &[String]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| crate::lang::fill(crate::lang::tr("não consegui criar pasta de dados ({})"), &[&e]))?;
    }
    let mut text = String::from("# O que o mascote lembra de você (um fato por linha; edite ou apague à vontade)\n");
    for fact in facts {
        text += fact;
        text += "\n";
    }
    crate::config::write_atomic(path, text.as_bytes())
}

/// Garante que o arquivo existe (para abrir no Bloco de Notas) e devolve o caminho.
pub fn create() -> Option<PathBuf> {
    create_at(&path()?)
}

pub fn create_at(path: &Path) -> Option<PathBuf> {
    // Só cria se com certeza não existe: na dúvida, não grava.
    if matches!(path.try_exists(), Ok(false)) {
        save(path, &[]).ok()?;
    }
    path.is_file().then(|| path.to_path_buf())
}

/// Só o arquivo local de fatos; a confirmação é feita pela tela de Configurações.
pub fn forget_all() -> Result<(), String> {
    forget_at(path().as_deref())
}

fn forget_at(path: Option<&Path>) -> Result<(), String> {
    let path = path.ok_or_else(|| tr("Não consegui apagar a memória: a pasta de dados está indisponível (%APPDATA%). Verifique a pasta e tente de novo.").to_string())?;
    // Uma tentativa, sem pré-checagem que esconda erro de acesso. Nunca recorre
    // a apagar diretórios, alterar permissões ou truncar o arquivo.
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(fill(
            tr("Não consegui apagar a memória em {}.\nFeche programas que estejam usando o arquivo, confira o acesso à pasta e tente de novo.\n\n{}"),
            &[&path.display(), &e],
        )),
    }
}

fn merge(facts: &mut Vec<String>, new: &[String], today: &str) {
    for fact in new {
        let fact = format!("({today}) {fact}");
        let key = fact.split_once(") ").map_or(fact.as_str(), |(_, f)| f).to_lowercase();
        facts.retain(|f| f.split_once(") ").map_or(f.as_str(), |(_, old)| old).to_lowercase() != key);
        facts.push(fact);
    }
    let excess = facts.len().saturating_sub(MAX_FACTS);
    facts.drain(..excess);
}

/// O que aconteceu com o que a resposta mandou lembrar.
#[derive(Debug, PartialEq)]
pub enum Kept {
    /// A memória está desligada.
    Off,
    /// A resposta não trouxe nada para guardar.
    NoFacts,
    /// Só trouxe coisas que parecem sensíveis.
    Rejected,
    /// Gravado no arquivo (`rejected`: parte ficou de fora).
    Saved { rejected: bool },
    /// A gravação falhou; o que já estava no arquivo continua lá.
    Failed(String),
    /// O arquivo existe mas não pode ser usado (e não é tocado).
    Unavailable(String),
}

impl Kept {
    /// O que a caixa de aviso mostra quando a gravação não aconteceu.
    pub fn warning(&self) -> Option<String> {
        let (lead, e) = match self {
            Kept::Failed(e) => (tr("Não consegui guardar isso na memória."), e),
            Kept::Unavailable(e) => (tr("Não guardei: o arquivo da memória não pode ser usado."), e),
            _ => return None,
        };
        Some(format!("{lead}\n\n{e}"))
    }
}

/// Guarda (ou não) e diz a verdade sobre o que foi parar no arquivo.
/// Uma tentativa só: nada é repetido por conta própria.
pub fn keep(path: Option<&Path>, enabled: bool, facts: &[String], rejected: usize, today: &str) -> Kept {
    if facts.is_empty() && rejected == 0 {
        return Kept::NoFacts;
    }
    if !enabled {
        return Kept::Off;
    }
    if facts.is_empty() {
        return Kept::Rejected;
    }
    let Some(path) = path else { return Kept::Failed("pasta de dados indisponível (%APPDATA%)".into()) };
    let mut all = match load_from(path) {
        Ok(all) => all,
        Err(e) => return Kept::Unavailable(e),
    };
    merge(&mut all, facts, today);
    match save(path, &all) {
        Ok(()) => Kept::Saved { rejected: rejected > 0 },
        Err(e) => Kept::Failed(e),
    }
}

/// (texto do balão, texto que fica na conversa). "Anotado!" só com `Saved`.
pub fn reply_text(answer: &str, kept: &Kept) -> (String, String) {
    let notice = match kept {
        Kept::Off => Some(tr("A memória está desligada: não guardei isso.")),
        Kept::Rejected => Some(tr("Não guardei isso na memória (parece dado sensível).")),
        Kept::Saved { rejected: true } => Some(tr("Parte não foi guardada (parece dado sensível).")),
        Kept::Failed(_) => Some(tr("Não consegui guardar isso na memória.")),
        Kept::Unavailable(_) => Some(tr("Não guardei: o arquivo da memória não pode ser usado.")),
        Kept::NoFacts | Kept::Saved { rejected: false } => None,
    };
    if !answer.is_empty() {
        // A conversa fica só com a resposta; o aviso é do app, não do modelo.
        let bubble = notice.map_or_else(|| answer.to_string(), |n| format!("{answer}\n{n}"));
        return (bubble, answer.to_string());
    }
    let text = match kept {
        Kept::Saved { rejected: false } => tr("Anotado!").to_string(),
        Kept::Saved { rejected: true } => format!("{} {}", tr("Anotado!"), notice.unwrap_or_default()),
        _ => notice.unwrap_or_else(|| tr("Não guardei nada desta vez.")).to_string(),
    };
    (text.clone(), text)
}

/// Sem memória, o modelo também não deve prometer que vai lembrar.
pub fn off_prompt() -> &'static str {
    if lang::is_english() {
        " You keep no memories right now; never say you noted or will remember something."
    } else {
        " Você não guarda lembranças agora; nunca diga que anotou ou que vai lembrar de algo."
    }
}

/// Separa a resposta da IA em (o que aparece no balão, fatos para lembrar).
pub fn split_reply(reply: &str) -> (String, Vec<String>, usize) {
    let mut shown = Vec::new();
    let mut facts = Vec::new();
    let mut rejected = 0;
    for line in reply.lines() {
        let trimmed = line.trim();
        match trimmed.get(..MARK.len()).filter(|head| head.eq_ignore_ascii_case(MARK)) {
            Some(_) => {
                let fact = clean_line(trimmed[MARK.len()..].trim(), MAX_FACT);
                if sensitive(&fact) {
                    rejected += 1;
                } else if !fact.is_empty() {
                    facts.push(fact);
                }
            }
            None => shown.push(line),
        }
    }
    (shown.join("\n").trim().to_string(), facts, rejected)
}

/// Parece senha, documento, cartão ou contato? Então não guarda.
fn sensitive(fact: &str) -> bool {
    let lower = fact.to_lowercase();
    let words = [
        "senha", "password", "cpf", "rg ", "cartão", "cartao", "conta bancária", "pix", "token", "chave", "credit card",
        "bank account", "social security", "passport",
    ];
    let long_number = fact.split(|c: char| !c.is_ascii_digit()).any(|digits| digits.len() >= 6);
    words.iter().any(|w| lower.contains(w)) || long_number || fact.contains('@')
}

/// Trecho do prompt com as lembranças e a instrução de marcar coisas novas.
pub fn prompt(facts: &[String], today: &str) -> String {
    if lang::is_english() {
        let mut text = format!(
            " Today is {today}. If the person tells you something personal worth remembering later (plans, \
             likes, events like an exam or a trip), add at the end of your answer a separate line starting \
             with \"LEMBRAR:\" (exactly this word) and the fact in a few words, in the third person. Never \
             keep passwords, documents, health or financial data. Never claim you noted or will remember \
             it: the app is the one that confirms."
        );
        if !facts.is_empty() {
            text += " What you remember about the person (date in parentheses; use it naturally, don't list it): ";
            text += &facts.join("; ");
            text += ".";
        }
        return text;
    }
    let mut text = format!(
        " Hoje é {today}. Se a pessoa contar algo pessoal que valha lembrar depois (planos, gostos, \
         eventos como uma prova ou uma viagem), acrescente no fim da resposta uma linha separada \
         começando com \"LEMBRAR:\" e o fato em poucas palavras, na terceira pessoa e com acentos. Nunca guarde \
         senhas, documentos, dados de saúde ou financeiros. Não diga que anotou nem que vai lembrar: \
         quem confirma é o app."
    );
    if !facts.is_empty() {
        text += " O que você lembra sobre a pessoa (data entre parênteses; use com naturalidade, sem listar): ";
        text += &facts.join("; ");
        text += ".";
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembered_lines_are_taken_out_of_the_bubble() {
        let (shown, facts, _) = split_reply("Boa sorte na prova!\nLEMBRAR: tem prova de cálculo na sexta\nlembrar: gosta de gatos");
        assert_eq!(shown, "Boa sorte na prova!");
        assert_eq!(facts, vec!["tem prova de cálculo na sexta", "gosta de gatos"]);
    }

    #[test]
    fn sensitive_things_are_never_kept() {
        let reply = "Ok!\nLEMBRAR: a senha do wifi é abc\nLEMBRAR: CPF 12345678900\nLEMBRAR: email eu@x.com\nLEMBRAR: gosta de café";
        assert_eq!(split_reply(reply).1, vec!["gosta de café"]);
    }

    #[test]
    fn facts_are_dated_deduplicated_and_capped() {
        let mut facts = Vec::new();
        merge(&mut facts, &["gosta de café".into()], "01/09");
        merge(&mut facts, &["Gosta de café".into()], "28/09");
        assert_eq!(facts, vec!["(28/09) Gosta de café"]);
        for i in 0..40 {
            merge(&mut facts, &[format!("fato {i}")], "28/09");
        }
        assert_eq!(facts.len(), MAX_FACTS);
        assert_eq!(facts.last().map(String::as_str), Some("(28/09) fato 39"));
    }
}

#[cfg(test)]
mod outcomes;
