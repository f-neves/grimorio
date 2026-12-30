//! O que a tela fica sabendo de cada quadro, na ordem em que precisa saber.
//!
//! A leitura que acaba sem resposta final vira pergunta, nunca entrada. É o único ponto em que se
//! mexe na resposta das regras, e só para perguntar mais.

use grimorio_core::scan::{Decision, Outcome, ScanIndex};
use grimorio_core::storage::StoreError;

use crate::session::{Proxy, Step, asked};
use crate::watch::Change;

/// O que a pessoa pode fazer para a câmera ler melhor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hint {
    TooFar,
    TwoCards,
}

/// Uma notícia para a tela. As leituras contam do 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum News {
    /// Já se sabe a carta, e a edição ainda não.
    Name { reading: u64, name: String },
    /// A primeira leitura desde que a câmera ficou vazia. Vem antes da decisão desta.
    Unbroken { reading: u64, from: u64 },
    /// A última palavra sobre a carta. Uma por leitura.
    Decision {
        reading: u64,
        decision: Box<Decision>,
    },
    /// A carta saiu, ou outra tomou o lugar dela. Nada mais vem desta leitura.
    Gone { reading: u64 },
    /// Só quando muda, e de novo a cada leitura. `None` apaga o aviso. A carta que sai o apaga sem ele.
    Hint(Option<Hint>),
    /// O que a linha da direita diz, quando cresce.
    Proxy { reading: u64, is_certain: bool },
}

/// Conta o que mudou de um quadro para o outro.
#[derive(Debug, Default)]
pub struct Teller {
    /// A leitura em curso. Zero é nenhuma.
    reading: u64,
    /// A última que começou. Depois que a carta sai, os quadros sem dono ainda trazem o número dela.
    newest: u64,
    is_named: bool,
    is_answered: bool,
    /// A última resposta que não foi final.
    last: Option<Decision>,
    hint: Option<Hint>,
    proxy: Proxy,
}

impl Teller {
    /// Um quadro, com o que [`crate::Session::push`] devolveu.
    pub fn step(&mut self, step: Step, index: &dyn ScanIndex) -> Result<Vec<News>, StoreError> {
        let mut news = Vec::new();
        let is_new = step.reading > self.newest;
        if step.change == Change::Gone || is_new {
            news.extend(self.leave(index)?);
        }
        if is_new {
            (self.reading, self.newest) = (step.reading, step.reading);
            let (reading, from) = (step.reading, step.unbroken_from);
            news.push(News::Unbroken { reading, from });
        }
        let hint = match () {
            () if step.change == Change::Gone => None,
            () if step.crowded => Some(Hint::TwoCards),
            () if step.small => Some(Hint::TooFar),
            () => None,
        };
        if hint != self.hint {
            self.hint = hint;
            news.push(News::Hint(hint));
        }
        if let Some(decision) = step.decision {
            news.extend(self.decided(decision));
        }
        news.extend(self.proxy(step.proxy));
        Ok(news)
    }

    /// Uma resposta da leitura em curso: a do quadro, ou a que o prazo obrigou a dar.
    pub fn decided(&mut self, decision: Decision) -> Vec<News> {
        // Depois da última palavra, a tela já fez o que tinha de fazer.
        if self.reading == 0 || self.is_answered {
            return Vec::new();
        }
        let reading = self.reading;
        let mut news = Vec::new();
        if decision.is_final {
            self.is_answered = true;
            self.last = None;
            let decision = Box::new(decision);
            news.push(News::Decision { reading, decision });
            return news;
        }
        if !self.is_named
            && let Some(name) = name_of(&decision)
        {
            let name = name.to_owned();
            self.is_named = true;
            news.push(News::Name { reading, name });
        }
        self.last = Some(decision);
        news
    }

    /// O que a linha da direita já disse.
    pub fn proxy(&mut self, proxy: Proxy) -> Option<News> {
        let is_news = proxy != self.proxy && proxy != Proxy::No && self.reading != 0;
        self.proxy = proxy;
        is_news.then_some(News::Proxy {
            reading: self.reading,
            is_certain: proxy == Proxy::Certain,
        })
    }

    /// Larga a leitura em curso sem dizer nada: nada mais vem dela.
    pub fn forget(&mut self) {
        *self = Self {
            newest: self.newest,
            ..Self::default()
        };
    }

    /// Acaba a leitura em curso: a carta saiu, ou a câmera vai fechar.
    pub fn leave(&mut self, index: &dyn ScanIndex) -> Result<Vec<News>, StoreError> {
        let reading = std::mem::take(&mut self.reading);
        let last = self.last.take();
        (self.is_named, self.is_answered) = (false, false);
        self.proxy = Proxy::No;
        // A tela apaga o aviso junto com a carta. O que ainda valer vai de novo, na leitura seguinte.
        self.hint = None;
        if reading == 0 {
            return Ok(Vec::new());
        }
        let mut news = Vec::new();
        // Também sem nome lido: o rodapé já diz entre quais ela está.
        if let Some(last) = last.filter(|last| last.outcome != Outcome::NoAnswer) {
            let mut decision = asked(last, index)?;
            decision.is_final = true;
            let decision = Box::new(decision);
            news.push(News::Decision { reading, decision });
        }
        news.push(News::Gone { reading });
        Ok(news)
    }
}

/// O nome em inglês, se já se sabe a carta.
fn name_of(decision: &Decision) -> Option<&str> {
    match (&decision.outcome, &decision.card) {
        (Outcome::NoAnswer, _) => None,
        (Outcome::Enter(print), _) => Some(&print.name),
        (Outcome::EnterCard(card), _) | (_, Some(card)) => Some(&card.name),
        _ => None,
    }
}
