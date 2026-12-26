//! A resposta da conversa não se perde: fica guardada até dar para mostrar.

/// O que fazer agora com a conversa.
#[derive(Debug, PartialEq)]
pub enum Step {
    Nothing,
    /// Mostrar que ainda está pensando.
    Thinking,
    /// Mostrar o resultado (e ele passa a ser considerado entregue).
    Show(String),
    /// Avisar na bandeja que há um resultado esperando (uma vez só, sem o texto).
    Notify { failed: bool },
}

#[derive(Default)]
pub struct Delivery {
    last_id: u64,
    /// Qual conversa é a atual.
    conversation: u64,
    /// Pedido a caminho: (id, conversa em que foi feito).
    waiting: Option<(u64, u64)>,
    /// Resultado ainda não mostrado: (texto, teve falha).
    ready: Option<(String, bool)>,
    notified: bool,
    thinking_shown: bool,
}

impl Delivery {
    /// Aceita uma mensagem (`None` = já há uma a caminho).
    pub fn send(&mut self) -> Option<u64> {
        if self.waiting.is_some() {
            return None;
        }
        self.last_id += 1;
        self.waiting = Some((self.last_id, self.conversation));
        self.thinking_shown = false;
        Some(self.last_id)
    }

    pub fn thinking(&self) -> bool {
        self.waiting.is_some()
    }

    /// Outro balão da conversa cobriu o "...": mostra de novo quando ele sair.
    pub fn covered(&mut self) {
        self.thinking_shown = false;
    }

    /// Outro mascote ou idioma: a conversa recomeça, mas a resposta ainda é entregue.
    pub fn new_conversation(&mut self) {
        self.conversation += 1;
    }

    /// `None` = resposta repetida ou desconhecida; `Some(true)` = da conversa atual.
    pub fn arrived(&mut self, id: u64) -> Option<bool> {
        let (_, conversation) = self.waiting.filter(|w| w.0 == id)?;
        self.waiting = None;
        Some(conversation == self.conversation)
    }

    /// Junta ao que ainda não foi visto: nada é sobrescrito.
    pub fn ready(&mut self, text: String, failed: bool) {
        self.ready = Some(match self.ready.take() {
            Some((old, old_failed)) => (format!("{old}\n{text}"), failed || old_failed),
            None => (text, failed),
        });
        self.notified = false;
    }

    /// `can_show`: o balão apareceria agora. `away`: mascote escondido (por você ou
    /// por tela cheia). `bubble_free`: não há outro balão na tela.
    pub fn step(&mut self, can_show: bool, away: bool, bubble_free: bool) -> Step {
        if can_show {
            if let Some((text, _)) = self.ready.take() {
                return Step::Show(text);
            }
            if self.thinking() && bubble_free && !self.thinking_shown {
                self.thinking_shown = true;
                return Step::Thinking;
            }
            return Step::Nothing;
        }
        self.thinking_shown = false;
        if away && !self.notified {
            if let Some((_, failed)) = self.ready {
                self.notified = true;
                return Step::Notify { failed };
            }
        }
        Step::Nothing
    }
}

#[cfg(test)]
mod tests;
