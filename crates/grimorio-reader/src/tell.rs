//! O que a tela fica sabendo de cada quadro, na ordem em que precisa saber.
//!
//! A leitura que acaba sem resposta final vira pergunta, nunca entrada. É o único ponto em que se
//! mexe na resposta das regras, e só para perguntar mais.

use grimorio_core::scan::{Decision, Outcome, Print, ProxyClue, ProxyMark, ProxySign, ScanIndex};
use grimorio_core::storage::StoreError;

use crate::session::{Proxy, Step, asked};
use crate::sharp::Lack;
use crate::watch::Change;

/// O que a pessoa pode fazer para a câmera ler melhor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hint {
    TooFar,
    TwoCards,
    /// Falta luz, e a lanterna está apagada.
    TooDark,
    /// Os quadros saem tremidos ou fora de foco.
    Unsteady,
}

/// Uma notícia para a tela. As leituras contam do 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum News {
    /// Já se sabe a carta, e a edição ainda não.
    Name {
        reading: u64,
        name: String,
        title: Option<String>,
    },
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
    /// Um sinal de proxy que não veio na última palavra. Sai depois dela, um por impressão que ela
    /// trouxe, e de novo só se a dúvida virar certeza.
    Proxy { reading: u64, mark: ProxyMark },
}

/// Conta o que mudou de um quadro para o outro.
#[derive(Debug, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "cada um muda por um motivo, e nenhum exclui o outro"
)]
pub struct Teller {
    /// A leitura em curso. Zero é nenhuma.
    reading: u64,
    /// A última que começou. Depois que a carta sai, os quadros sem dono ainda trazem o número dela.
    newest: u64,
    is_named: bool,
    is_answered: bool,
    /// O de [`Step::has_card`].
    has_card: bool,
    /// O "nada" que o prazo deu antes de haver sinal de carta.
    unsaid: Option<Decision>,
    /// A pessoa mandou ler de novo, e ainda não ouviu resposta: até lá o "nada" também serve.
    is_awaited: bool,
    /// As impressões da última palavra, pela edição e pelo número.
    prints: Vec<(String, String)>,
    /// O que a tela já sabe delas.
    marks: Vec<ProxyMark>,
    /// A última resposta que não foi final.
    last: Option<Decision>,
    /// A dúvida que a tela tem desta leitura. `None` depois que a carta entrou.
    doubt: Option<Doubt>,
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
        self.has_card = step.has_card;
        // Antes da resposta: ela já sai com o que a linha disse até aqui.
        news.extend(self.proxy(step.proxy));
        if let Some(decision) = step.decision {
            news.extend(self.decided(decision));
        }
        if self.has_card
            && let Some(unsaid) = self.unsaid.take()
            && !self.is_answered
        {
            news.extend(self.decided(unsaid));
        }
        // Depois da resposta: a que vem neste quadro já cala o que faltava para ela.
        let lack = step.lack.filter(|_| self.has_card && !self.is_told());
        let hint = match lack {
            _ if step.change == Change::Gone => None,
            _ if step.crowded => Some(Hint::TwoCards),
            _ if step.small => Some(Hint::TooFar),
            Some(Lack::Light) => Some(Hint::TooDark),
            Some(Lack::Steadiness) => Some(Hint::Unsteady),
            None => None,
        };
        news.extend(self.advise(hint));
        Ok(news)
    }

    /// A tela já tem o que dizer desta carta? O "nada" não conta: é quando o aviso mais ajuda.
    fn is_told(&self) -> bool {
        self.is_answered && !self.doubt.as_ref().is_some_and(Doubt::is_nothing)
    }

    fn advise(&mut self, hint: Option<Hint>) -> Option<News> {
        (hint != self.hint).then(|| {
            self.hint = hint;
            News::Hint(hint)
        })
    }

    /// Uma resposta da leitura em curso: a do quadro, ou a que o prazo obrigou a dar.
    pub fn decided(&mut self, decision: Decision) -> Vec<News> {
        if self.reading == 0 {
            return Vec::new();
        }
        // Nada lido, e nem sinal de carta: a tela não conta uma. O "nada" espera ela aparecer.
        if decision.outcome == Outcome::NoAnswer && !self.has_card && !self.is_awaited {
            if decision.is_final {
                self.unsaid = Some(decision);
            }
            return Vec::new();
        }
        // A carta em dúvida continua a ser lida. O que entrou não muda mais: só o sinal de proxy se junta.
        if self.is_answered {
            return if decision.is_final && self.is_better(&decision) {
                self.answer(decision)
            } else {
                self.mark(decision.proxies)
            };
        }
        let reading = self.reading;
        let mut news = Vec::new();
        if decision.is_final {
            self.is_answered = true;
            self.last = None;
            news.extend(self.answer(decision));
            return news;
        }
        if !self.is_named
            && let Some(name) = name_of(&decision)
        {
            let (name, title) = (name.to_owned(), decision.title.clone());
            self.is_named = true;
            news.push(News::Name {
                reading,
                name,
                title,
            });
        }
        self.last = Some(decision);
        news
    }

    /// A resposta nova muda a dúvida que a tela tem? Só para melhor: do nada para qualquer uma, e da
    /// pergunta para a entrada ou, uma vez, para uma pergunta menor.
    fn is_better(&self, new: &Decision) -> bool {
        let Some(doubt) = &self.doubt else {
            return false;
        };
        if new.outcome == Outcome::NoAnswer {
            return false;
        }
        if doubt.is_nothing() {
            return true;
        }
        let prints = prints_of(&new.outcome);
        let is_about = !prints.is_empty() && prints.iter().all(|print| doubt.is_about(print));
        if !is_about || is_entry(&new.outcome) {
            return is_about;
        }
        let Outcome::AskPrint {
            prints: old,
            has_more,
        } = &doubt.told.outcome
        else {
            return false;
        };
        let is_smaller = match &new.outcome {
            Outcome::AskFinish { .. } | Outcome::AskProxy(_) => true,
            Outcome::AskPrint { has_more: true, .. } => false,
            // Com a lista cortada, a mesma carta basta: a impressão pode ter ficado de fora.
            _ => {
                let is_old = |print: &Print| old.iter().any(|own| is_one(own, print));
                let is_fewer = prints.len() < old.len();
                is_fewer
                    && if *has_more {
                        prints.iter().all(|print| doubt.is_same_card(print))
                    } else {
                        prints.iter().all(is_old)
                    }
            }
        };
        !doubt.is_second && is_smaller
    }

    /// O que a linha da direita já disse. Antes da última palavra ainda não há impressão a marcar: o
    /// sinal espera por ela.
    pub fn proxy(&mut self, proxy: Proxy) -> Vec<News> {
        self.proxy = proxy;
        if self.is_answered {
            self.printed()
        } else {
            Vec::new()
        }
    }

    /// A última palavra, e o que a linha da direita já tinha dito.
    fn answer(&mut self, decision: Decision) -> Vec<News> {
        let pair = |print: &Print| (print.set.clone(), print.number.clone());
        self.prints = prints_of(&decision.outcome).iter().map(pair).collect();
        self.marks.clone_from(&decision.proxies);
        let is_second = self.doubt.as_ref().is_some_and(|own| !own.is_nothing());
        self.doubt = (!is_entry(&decision.outcome)).then(|| Doubt {
            told: decision.clone(),
            is_second,
        });
        self.is_awaited = false;
        let reading = self.reading;
        let decision = Box::new(decision);
        let mut news = vec![News::Decision { reading, decision }];
        news.extend(self.printed());
        // A do prazo vem sem quadro novo, e o aviso ficaria na tela até o seguinte.
        if self.is_told() && matches!(self.hint, Some(Hint::TooDark | Hint::Unsteady)) {
            news.extend(self.advise(None));
        }
        news
    }

    /// "Proxy" escrito na carta vale para qualquer impressão que ela seja.
    fn printed(&mut self) -> Vec<News> {
        let sign = match self.proxy {
            Proxy::No => return Vec::new(),
            Proxy::Once => ProxySign::Doubt,
            Proxy::Certain => ProxySign::Certain,
        };
        let mark = |(set, number): &(String, String)| ProxyMark {
            set: set.clone(),
            number: number.clone(),
            sign,
            clue: ProxyClue::Printed,
        };
        let marks = self.prints.iter().map(mark).collect();
        self.mark(marks)
    }

    /// Conta os sinais novos, só das impressões que a tela tem.
    fn mark(&mut self, marks: Vec<ProxyMark>) -> Vec<News> {
        let mut news = Vec::new();
        for mark in marks {
            let is_its =
                |(set, number): &(String, String)| (set, number) == (&mark.set, &mark.number);
            let is_told = |old: &ProxyMark| {
                (&old.set, &old.number, old.clue) == (&mark.set, &mark.number, mark.clue)
                    && old.sign >= mark.sign
            };
            if self.prints.iter().any(is_its) && !self.marks.iter().any(is_told) {
                self.marks.push(mark.clone());
                let reading = self.reading;
                news.push(News::Proxy { reading, mark });
            }
        }
        news
    }

    /// Larga a leitura em curso sem dizer nada, para ler de novo: nada mais vem dela. A tela espera a
    /// resposta seguinte, e a ouve no prazo mesmo sem sinal de carta.
    pub fn forget(&mut self) {
        *self = Self {
            newest: self.newest,
            is_awaited: true,
            ..Self::default()
        };
    }

    /// Acaba a leitura em curso: a carta saiu, ou a câmera vai fechar.
    pub fn leave(&mut self, index: &dyn ScanIndex) -> Result<Vec<News>, StoreError> {
        let mut news = Vec::new();
        // Também sem nome lido: o rodapé já diz entre quais ela está.
        let last = self.last.take();
        if let Some(last) = last.filter(|last| last.outcome != Outcome::NoAnswer) {
            let mut decision = asked(last, index)?;
            decision.is_final = true;
            news = self.answer(decision);
        }
        if self.reading != 0 {
            let reading = self.reading;
            news.push(News::Gone { reading });
        }
        // Os avisos também: a tela os apaga junto com a carta. O que ainda valer vai de novo, na
        // leitura seguinte.
        *self = Self {
            newest: self.newest,
            is_awaited: self.is_awaited,
            ..Self::default()
        };
        Ok(news)
    }
}

#[derive(Debug)]
struct Doubt {
    told: Decision,
    /// Já é a segunda pergunta desta leitura: agora só a entrada a muda.
    is_second: bool,
}

impl Doubt {
    fn is_nothing(&self) -> bool {
        self.told.outcome == Outcome::NoAnswer
    }

    /// A impressão é da carta por que se perguntou? A carta pode ter sido trocada sem a câmera ver, e a
    /// resposta da segunda não pode apagar a pergunta da primeira.
    fn is_about(&self, print: &Print) -> bool {
        let asked = prints_of(&self.told.outcome);
        let is_listed = asked.iter().any(|own| is_one(own, print));
        self.is_same_card(print) || (self.told.card.is_none() && is_listed)
    }

    /// Perguntou-se por uma carta só, e a impressão é dela?
    fn is_same_card(&self, print: &Print) -> bool {
        if let Some(card) = &self.told.card {
            return card.card == print.card;
        }
        let asked = prints_of(&self.told.outcome);
        !asked.is_empty() && asked.iter().all(|own| own.card == print.card)
    }
}

const fn is_entry(outcome: &Outcome) -> bool {
    matches!(outcome, Outcome::Enter(_) | Outcome::EnterCard(_))
}

fn is_one(one: &Print, other: &Print) -> bool {
    (&one.set, &one.number) == (&other.set, &other.number)
}

fn prints_of(outcome: &Outcome) -> &[Print] {
    match outcome {
        Outcome::Enter(print) | Outcome::AskProxy(print) => std::slice::from_ref(&**print),
        Outcome::AskPrint { prints, .. } => prints,
        Outcome::AskFinish { prints } => &prints[..],
        // No modo do nome, a impressão é a pessoa quem diz.
        Outcome::EnterCard(_) | Outcome::AskCard { .. } | Outcome::NoAnswer => &[],
    }
}

/// O nome em inglês, se já se sabe a carta.
fn name_of(decision: &Decision) -> Option<&str> {
    match (&decision.outcome, &decision.card) {
        (Outcome::NoAnswer, _) => None,
        (Outcome::Enter(print) | Outcome::AskProxy(print), _) => Some(&print.name),
        (Outcome::EnterCard(card), _) | (_, Some(card)) => Some(&card.name),
        _ => None,
    }
}
