//! A leva: as cartas que passaram pela câmera, na ordem, e o que houve com cada uma. Nada aqui
//! toca na página.

use grimorio_core::{
    csv::CardFinish,
    scan::{Decision, Outcome, Print},
    storage::StoreError,
};

use super::BatchCard;
use crate::{collection_list::counted, failure::is_unsure, parts::MAX_QUANTITY};

/// Por que a carta não entrou sozinha.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Doubt {
    /// Mais de uma edição serve. Os códigos das primeiras.
    Edition(Vec<String>),
    /// Pode ser a comum ou a foil.
    Foil,
    /// Pode ser uma ficha, que o índice não tem.
    Token,
}

/// Até onde se chegou com a carta.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Step {
    /// Na câmera, sem resposta ainda.
    Waiting,
    /// Saiu, ou a tela fechou, antes da resposta.
    Left,
    /// O leitor desistiu de saber o que é.
    Unread,
    Doubt(Doubt),
    /// Igual à vizinha: pode ser a mesma, que saiu e voltou.
    Again(Box<Known>),
    /// Era mesmo a vizinha.
    Same,
    In(Box<Known>),
}

/// O que se grava dela.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Known {
    print: Print,
    lang: Option<String>,
    finish: CardFinish,
}

impl Known {
    /// "ABC 146", como está escrito na carta.
    pub(super) fn code(&self) -> String {
        code(&self.print)
    }

    /// "ABC 146 · 2009 · comum".
    pub(super) fn detail(&self) -> String {
        let finish = match self.finish {
            CardFinish::Nonfoil => "comum",
            CardFinish::Foil => "foil",
            CardFinish::Etched => "etched",
        };
        let year = self.print.released_at.get(..4).unwrap_or_default();
        [&self.code(), year, finish]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    }

    fn is_like(&self, other: &Self) -> bool {
        let key = |known: &Self| (known.print.set.clone(), known.print.number.clone());
        key(self) == key(other)
    }
}

fn code(print: &Print) -> String {
    let set = print.printed_set.to_uppercase();
    format!("{set} {}", print.printed_number)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Entry {
    pub(super) no: u64,
    pub(super) name: Option<String>,
    pub(super) step: Step,
    /// Quantas cópias a pessoa quer.
    pub(super) copies: u32,
    /// Quantas o banco tem. `None` quando ele caiu sem dizer.
    pub(super) stored: Option<u32>,
    /// Quantas vão no pedido que está a caminho.
    writing: Option<u32>,
    pub(super) error: Option<StoreError>,
}

impl Entry {
    fn new(no: u64) -> Self {
        Self {
            no,
            name: None,
            step: Step::Waiting,
            copies: 0,
            stored: Some(0),
            writing: None,
            error: None,
        }
    }

    fn known(&self) -> Option<&Known> {
        match &self.step {
            Step::In(known) | Step::Again(known) => Some(known),
            _ => None,
        }
    }

    pub(super) fn is_settled(&self) -> bool {
        self.stored == Some(self.copies)
    }

    /// Falta algo que só a pessoa pode fazer?
    pub(super) fn needs_care(&self) -> bool {
        match self.step {
            Step::In(_) => self.error.is_some(),
            Step::Waiting | Step::Same => false,
            Step::Left | Step::Unread | Step::Doubt(_) | Step::Again(_) => true,
        }
    }

    /// O que houve com a gravação que falhou, sem o motivo.
    pub(super) fn trouble(&self) -> String {
        match (self.stored, self.copies) {
            (None, 0) => "Não sei se saiu da coleção.".to_owned(),
            (None, _) => "Não sei se foi gravada.".to_owned(),
            (Some(0), _) => "Não foi gravada.".to_owned(),
            (Some(_), 0) => "Não saiu da coleção.".to_owned(),
            (Some(stored), copies) => {
                let stored = counted(stored.into(), "cópia", "cópias");
                format!("Ficou com {stored}, e não com {copies}.")
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Batch {
    id: String,
    /// O número da última carta de quando o leitor abriu: a conta dele recomeça.
    base: u64,
    /// Em ordem de número.
    entries: Vec<Entry>,
}

impl Batch {
    /// O leitor vai contar do começo. A leva é a mesma.
    pub(super) fn open(&mut self, new_id: impl FnOnce() -> String) {
        if self.id.is_empty() {
            self.id = new_id();
        }
        self.leave();
        self.base = self.entries.last().map_or(0, |entry| entry.no);
    }

    /// Ninguém mais espera resposta.
    pub(super) fn leave(&mut self) {
        for entry in &mut self.entries {
            if entry.step == Step::Waiting {
                entry.step = Step::Left;
            }
        }
    }

    pub(super) fn get(&self, no: u64) -> Option<&Entry> {
        let at = self.entries.binary_search_by_key(&no, |entry| entry.no);
        self.entries.get(at.ok()?)
    }

    fn get_mut(&mut self, no: u64) -> Option<&mut Entry> {
        let at = self.entries.binary_search_by_key(&no, |entry| entry.no);
        self.entries.get_mut(at.ok()?)
    }

    /// A carta desta leitura, que pode ser mais velha que a da câmera.
    fn at(&mut self, reading: u64) -> usize {
        let no = self.base + reading;
        match self.entries.binary_search_by_key(&no, |entry| entry.no) {
            Ok(at) => at,
            Err(at) => {
                self.entries.insert(at, Entry::new(no));
                // As de antes já saíram, e a resposta delas ainda pode chegar.
                for entry in &mut self.entries[..at] {
                    if entry.step == Step::Waiting {
                        entry.step = Step::Left;
                    }
                }
                if at + 1 < self.entries.len() {
                    self.entries[at].step = Step::Left;
                }
                at
            }
        }
    }

    /// A da câmera, ou a última que passou.
    pub(super) fn current(&self) -> Option<&Entry> {
        self.entries.last()
    }

    pub(super) fn is_current(&self, reading: u64) -> bool {
        self.current()
            .is_some_and(|entry| entry.no == self.base + reading)
    }

    /// As outras que a tela mostra, da mais nova para a mais velha: as que pedem algo, as que se gravam e as duas
    /// últimas que se resolveram.
    pub(super) fn others(&self) -> Vec<u64> {
        let mut settled = 0;
        let others = self.entries.iter().rev().skip(1);
        let shown = others.filter(|entry| {
            // A que se grava de novo fica até a resposta.
            if entry.needs_care() || entry.writing.is_some() {
                return true;
            }
            settled += 1;
            settled <= 2
        });
        shown.map(|entry| entry.no).collect()
    }

    /// Quantas cópias estão gravadas.
    pub(super) fn count(&self) -> u32 {
        self.entries.iter().filter_map(|entry| entry.stored).sum()
    }

    /// Quantas cartas pedem algo da pessoa.
    pub(super) fn open_count(&self) -> usize {
        let open = self.entries.iter().filter(|entry| entry.needs_care());
        open.count()
    }

    pub(super) fn is_writing(&self) -> bool {
        self.entries.iter().any(|entry| entry.writing.is_some())
    }

    pub(super) fn is_writing_card(&self, no: u64) -> bool {
        self.get(no).is_some_and(|entry| entry.writing.is_some())
    }

    pub(super) fn named(&mut self, reading: u64, name: String) {
        let at = self.at(reading);
        let entry = &mut self.entries[at];
        if matches!(entry.step, Step::Waiting | Step::Left) && entry.name.is_none() {
            entry.name = Some(name);
        }
    }

    pub(super) fn gone(&mut self, reading: u64) {
        let no = self.base + reading;
        if let Some(entry) = self.get_mut(no)
            && entry.step == Step::Waiting
        {
            entry.step = Step::Left;
        }
    }

    /// A resposta final. Devolve o número da carta, se isto mudou algo nela: a que já se resolveu
    /// não muda por uma resposta repetida.
    pub(super) fn decide(&mut self, reading: u64, decision: Decision) -> Option<u64> {
        if !decision.is_final {
            return None;
        }
        let at = self.at(reading);
        let is_open = |step: &Step| matches!(step, Step::Waiting | Step::Left | Step::Unread);
        if !is_open(&self.entries[at].step) {
            return None;
        }
        let (name, step) = judge(decision);
        let step = match step {
            Step::In(known) if self.has_twin_beside(at, &known) => Step::Again(known),
            step => step,
        };
        let entry = &mut self.entries[at];
        if step == Step::Unread && entry.name.is_some() {
            // Do nome se sabe: falta só a edição.
            entry.step = Step::Doubt(Doubt::Edition(Vec::new()));
        } else {
            entry.step = step;
        }
        entry.name = name.or(entry.name.take());
        if matches!(entry.step, Step::In(_)) {
            entry.copies = 1;
        }
        Some(entry.no)
    }

    /// A carta que passou logo antes, ou logo depois, é igual? A que nem o nome se leu pode ter
    /// sido a mão na frente, e não separa duas. A que era a mesma também não.
    fn has_twin_beside(&self, at: usize, known: &Known) -> bool {
        let is_seen = |entry: &&Entry| entry.name.is_some() && entry.step != Step::Same;
        let before = self.entries[..at].iter().rev().find(is_seen);
        let after = self.entries[at + 1..].iter().find(is_seen);
        let mut beside = before.into_iter().chain(after);
        beside.any(|entry| entry.known().is_some_and(|other| other.is_like(known)))
    }

    pub(super) fn add_one(&mut self, no: u64) {
        if let Some(entry) = self.get_mut(no)
            && matches!(entry.step, Step::In(_))
        {
            entry.copies = (entry.copies + 1).min(MAX_QUANTITY);
        }
    }

    pub(super) fn undo(&mut self, no: u64) {
        if let Some(entry) = self.get_mut(no) {
            entry.copies = 0;
        }
    }

    /// Põe de volta a que se desfez, com uma cópia.
    pub(super) fn redo(&mut self, no: u64) {
        if let Some(entry) = self.get_mut(no)
            && matches!(entry.step, Step::In(_))
            && entry.copies == 0
        {
            entry.copies = 1;
        }
    }

    /// Diz se a igual à vizinha é outra cópia.
    pub(super) fn answer_twin(&mut self, no: u64, is_other: bool) {
        let Some(entry) = self.get_mut(no) else {
            return;
        };
        if let Step::Again(known) = &entry.step {
            if is_other {
                entry.step = Step::In(known.clone());
                entry.copies = 1;
            } else {
                entry.step = Step::Same;
            }
        }
    }

    /// O pedido que falta mandar desta carta. Um por vez: o que mudar no meio vai no seguinte.
    pub(super) fn next_write(&mut self, no: u64) -> Option<BatchCard> {
        let batch = self.id.clone();
        let entry = self.get_mut(no)?;
        let Step::In(known) = &entry.step else {
            return None;
        };
        if entry.writing.is_some() {
            return None;
        }
        entry.error = None;
        if entry.is_settled() {
            return None;
        }
        entry.writing = Some(entry.copies);
        let Known {
            print,
            lang,
            finish,
        } = known.as_ref().clone();
        Some(BatchCard {
            batch,
            no,
            print,
            lang,
            finish,
            copies: entry.copies,
        })
    }

    /// A resposta do banco. Diz se há mais o que mandar.
    pub(super) fn wrote(&mut self, no: u64, answer: Result<(), StoreError>) -> bool {
        let Some(entry) = self.get_mut(no) else {
            return false;
        };
        let sent = entry.writing.take();
        match answer {
            Ok(()) => {
                entry.stored = sent;
                !entry.is_settled()
            }
            Err(error) => {
                if is_unsure(&error) {
                    entry.stored = None;
                }
                if !entry.is_settled() {
                    entry.error = Some(error);
                }
                false
            }
        }
    }
}

/// O nome, se a resposta o traz, e o que fazer.
fn judge(decision: Decision) -> (Option<String>, Step) {
    let Decision {
        outcome,
        lang,
        maybe_foil,
        maybe_token,
        ..
    } = decision;
    match outcome {
        Outcome::Enter(print) => {
            let name = Some(print.name.clone());
            let has = |finish| print.finishes.contains(&finish);
            let is_common = has(CardFinish::Nonfoil) || print.finishes.is_empty();
            if maybe_token {
                return (name, Step::Doubt(Doubt::Token));
            }
            // Com a estrela lida, só é certa a que não existe de outro jeito.
            let is_sure = !is_common && print.finishes.len() == 1;
            if (maybe_foil || !is_common) && !is_sure {
                return (name, Step::Doubt(Doubt::Foil));
            }
            let finish = match print.finishes.first() {
                Some(only) if is_sure => *only,
                _ => CardFinish::Nonfoil,
            };
            let known = Known {
                print: *print,
                lang: lang.map(|read| read.lang),
                finish,
            };
            (name, Step::In(Box::new(known)))
        }
        Outcome::AskPrint { prints, .. } => {
            let name = prints.first().map(|print| print.name.clone());
            // Edições de cartas diferentes: nem o nome é certo.
            let is_one = prints.windows(2).all(|two| two[0].name == two[1].name);
            let doubt = if maybe_token {
                Doubt::Token
            } else {
                Doubt::Edition(prints.iter().take(3).map(code).collect())
            };
            (name.filter(|_| is_one), Step::Doubt(doubt))
        }
        // Só do modo do nome, que esta tela não pede.
        Outcome::EnterCard(card) => (Some(card.name), Step::Doubt(Doubt::Edition(Vec::new()))),
        Outcome::AskCard { .. } | Outcome::NoAnswer => (None, Step::Unread),
    }
}

#[cfg(test)]
mod tests {
    use grimorio_core::{
        csv::CardFinish,
        scan::{CardNo, Decision, Outcome, Print, PrintKind, Why},
        storage::StoreError,
    };

    use super::{Batch, Doubt, Step};

    fn print(name: &str, number: &str) -> Print {
        Print {
            card: CardNo(1),
            oracle_id: name.to_owned(),
            name: name.to_owned(),
            set: "abc".to_owned(),
            number: number.to_owned(),
            set_name: "Edição".to_owned(),
            released_at: "2009-07-17".to_owned(),
            kind: PrintKind::Regular,
            printed_set: "abc".to_owned(),
            printed_number: number.to_owned(),
            printed_total: None,
            has_token: false,
            has_named_token: false,
            titles: Vec::new(),
            langs: Vec::new(),
            finishes: vec![CardFinish::Nonfoil, CardFinish::Foil],
        }
    }

    fn decision(outcome: Outcome) -> Decision {
        Decision {
            outcome,
            why: Why::FooterAndName,
            is_final: true,
            by_choice: false,
            lang: None,
            maybe_foil: false,
            maybe_token: false,
            name_distance: Some(0),
        }
    }

    fn enter(name: &str, number: &str) -> Decision {
        decision(Outcome::Enter(Box::new(print(name, number))))
    }

    fn opened() -> Batch {
        let mut batch = Batch::default();
        batch.open(|| "leva".to_owned());
        batch
    }

    /// Manda tudo o que falta desta carta, e o banco aceita.
    fn save(batch: &mut Batch, no: u64) -> Vec<u32> {
        let mut sent = Vec::new();
        while let Some(card) = batch.next_write(no) {
            sent.push(card.copies);
            batch.wrote(no, Ok(()));
        }
        sent
    }

    #[test]
    fn a_sure_card_enters_once() {
        let mut batch = opened();
        batch.named(1, "Raposa".to_owned());
        assert_eq!(batch.decide(1, enter("Raposa", "146")), Some(1));
        assert_eq!(save(&mut batch, 1), [1]);
        // A mesma resposta de novo, ou outra, não mexe na que entrou.
        assert_eq!(batch.decide(1, enter("Coruja", "12")), None);
        assert_eq!(save(&mut batch, 1), [0_u32; 0]);
        assert_eq!(batch.count(), 1);
    }

    #[test]
    fn an_answer_that_may_still_change_is_not_used() {
        let mut batch = opened();
        let mut early = enter("Raposa", "146");
        early.is_final = false;
        assert_eq!(batch.decide(1, early), None);
        assert!(batch.current().is_none());
    }

    #[test]
    fn a_late_answer_goes_to_its_own_card() {
        let mut batch = opened();
        batch.named(1, "Raposa".to_owned());
        batch.named(2, "Coruja".to_owned());
        assert_eq!(batch.get(1).map(|entry| &entry.step), Some(&Step::Left));
        assert_eq!(batch.decide(1, enter("Raposa", "146")), Some(1));
        let current = batch.current().map(|entry| (entry.no, &entry.step));
        assert_eq!(current, Some((2, &Step::Waiting)));
        assert!(matches!(
            batch.get(1).map(|entry| &entry.step),
            Some(Step::In(_))
        ));
        // Até a de uma carta de que ainda não se tinha ouvido falar.
        let mut batch = opened();
        batch.named(2, "Coruja".to_owned());
        batch.named(1, "Raposa".to_owned());
        assert_eq!(batch.current().map(|entry| entry.no), Some(2));
        assert_eq!(batch.get(1).map(|entry| &entry.step), Some(&Step::Left));
    }

    #[test]
    fn the_same_card_twice_in_a_row_is_not_added_alone() {
        let mut batch = opened();
        batch.decide(1, enter("Raposa", "146"));
        // Uma leitura sem nome entre as duas, como a da mão na frente, não as separa.
        batch.decide(2, decision(Outcome::NoAnswer));
        batch.decide(3, enter("Raposa", "146"));
        assert!(matches!(
            batch.get(3).map(|entry| &entry.step),
            Some(Step::Again(_))
        ));
        assert!(batch.next_write(3).is_none());
        batch.answer_twin(3, true);
        assert_eq!(save(&mut batch, 3), [1]);
        // Com outra carta no meio, é cópia nova.
        batch.decide(4, enter("Coruja", "12"));
        batch.decide(5, enter("Raposa", "146"));
        assert_eq!(save(&mut batch, 5), [1]);
        // A resposta que chega fora de ordem também se compara com a de depois.
        let mut batch = opened();
        batch.decide(2, enter("Raposa", "146"));
        batch.decide(1, enter("Raposa", "146"));
        assert!(matches!(
            batch.get(1).map(|entry| &entry.step),
            Some(Step::Again(_))
        ));
        batch.answer_twin(1, false);
        assert!(batch.next_write(1).is_none());
        assert_eq!(batch.open_count(), 0);
        // A que volta pela terceira vez se compara com a que entrou, e não com a que era a mesma.
        let mut batch = opened();
        batch.decide(1, enter("Raposa", "146"));
        batch.decide(2, enter("Raposa", "146"));
        batch.answer_twin(2, false);
        batch.decide(3, enter("Raposa", "146"));
        assert!(matches!(
            batch.get(3).map(|entry| &entry.step),
            Some(Step::Again(_))
        ));
    }

    #[test]
    fn what_changes_during_a_write_goes_in_the_next() {
        let mut batch = opened();
        batch.decide(1, enter("Raposa", "146"));
        assert_eq!(batch.next_write(1).map(|card| card.copies), Some(1));
        batch.add_one(1);
        batch.add_one(1);
        assert!(batch.next_write(1).is_none(), "um pedido por vez");
        assert!(batch.wrote(1, Ok(())));
        assert_eq!(save(&mut batch, 1), [3]);
        batch.undo(1);
        assert_eq!(save(&mut batch, 1), [0]);
        batch.redo(1);
        assert_eq!(save(&mut batch, 1), [1]);
    }

    #[test]
    fn a_failure_is_told_and_can_be_repeated() {
        let mut batch = opened();
        batch.decide(1, enter("Raposa", "146"));
        batch.next_write(1);
        assert!(!batch.wrote(1, Err(StoreError::NoSpace)));
        let trouble = |batch: &Batch| batch.get(1).map(super::Entry::trouble);
        assert_eq!(trouble(&batch).as_deref(), Some("Não foi gravada."));
        assert_eq!(batch.open_count(), 1);
        // Caiu sem dizer: repetir manda o mesmo total.
        assert_eq!(batch.next_write(1).map(|card| card.copies), Some(1));
        batch.wrote(1, Err(StoreError::Interrupted));
        assert_eq!(trouble(&batch).as_deref(), Some("Não sei se foi gravada."));
        assert_eq!(save(&mut batch, 1), [1]);
        assert_eq!(batch.open_count(), 0);
        batch.add_one(1);
        batch.next_write(1);
        batch.wrote(1, Err(StoreError::NoSpace));
        assert_eq!(
            trouble(&batch).as_deref(),
            Some("Ficou com 1 cópia, e não com 2.")
        );
    }

    #[test]
    fn undoing_what_never_got_in_asks_nothing() {
        let mut batch = opened();
        batch.decide(1, enter("Raposa", "146"));
        batch.next_write(1);
        batch.wrote(1, Err(StoreError::NoSpace));
        batch.undo(1);
        assert!(batch.next_write(1).is_none());
        assert_eq!(batch.open_count(), 0);
        // Se não se sabe, pede.
        batch.redo(1);
        batch.next_write(1);
        batch.wrote(1, Err(StoreError::Interrupted));
        batch.undo(1);
        assert_eq!(save(&mut batch, 1), [0]);
    }

    #[test]
    fn the_star_and_the_token_are_never_guessed() {
        let step = |maybe_foil, maybe_token, finishes: &[CardFinish]| {
            let mut batch = opened();
            let mut print = print("Raposa", "146");
            print.finishes = finishes.to_vec();
            let mut decision = decision(Outcome::Enter(Box::new(print)));
            decision.maybe_foil = maybe_foil;
            decision.maybe_token = maybe_token;
            batch.decide(1, decision);
            let finish = batch.next_write(1).map(|card| card.finish);
            (batch.entries[0].step.clone(), finish)
        };
        let both = [CardFinish::Nonfoil, CardFinish::Foil];
        assert_eq!(step(true, false, &both).0, Step::Doubt(Doubt::Foil));
        assert_eq!(step(false, true, &both).0, Step::Doubt(Doubt::Token));
        assert_eq!(step(false, false, &both).1, Some(CardFinish::Nonfoil));
        // A que só existe em foil não tem o que perguntar.
        let foil = [CardFinish::Foil];
        assert_eq!(step(false, false, &foil).1, Some(CardFinish::Foil));
        assert_eq!(step(true, false, &foil).1, Some(CardFinish::Foil));
        let shiny = [CardFinish::Foil, CardFinish::Etched];
        assert_eq!(step(false, false, &shiny).0, Step::Doubt(Doubt::Foil));
    }

    #[test]
    fn a_card_that_was_not_read_may_be_read_later() {
        let mut batch = opened();
        batch.decide(1, decision(Outcome::NoAnswer));
        assert_eq!(
            batch.current().map(|entry| &entry.step),
            Some(&Step::Unread)
        );
        assert_eq!(batch.decide(1, enter("Raposa", "146")), Some(1));
        assert_eq!(save(&mut batch, 1), [1]);
    }

    #[test]
    fn a_new_visit_keeps_the_batch_and_counts_on() {
        let mut batch = opened();
        batch.decide(1, enter("Raposa", "146"));
        batch.named(2, "Coruja".to_owned());
        batch.open(|| "outra".to_owned());
        assert_eq!(batch.get(2).map(|entry| &entry.step), Some(&Step::Left));
        batch.decide(1, enter("Lobo", "88"));
        let card = batch.next_write(3);
        assert_eq!(
            card.map(|card| (card.batch, card.no)),
            Some(("leva".to_owned(), 3))
        );
        assert_eq!(batch.others(), [2, 1]);
    }
}
