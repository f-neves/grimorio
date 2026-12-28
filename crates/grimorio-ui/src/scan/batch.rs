//! A leva: as cartas que passaram pela câmera, na ordem, o que houve com cada uma e a fila do que
//! se pergunta. Nada aqui toca na página.

use std::{collections::BTreeMap, mem};

use grimorio_core::{
    csv::CardFinish,
    scan::{Decision, Outcome, Print},
    storage::StoreError,
};

use super::{
    Asked, BatchCard, CardState, Defaults, Entered, Keep, Kept, KeptBatch, KeptCard, Out, Question,
    ReadMarks,
};
use crate::{collection_list::counted, failure::is_unsure, parts::MAX_QUANTITY};

pub(super) const ENGLISH: &str = "en";

/// Por que o banco não tirou as cópias.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Block {
    Touched(u32),
    Gone,
    /// O local da carta foi excluído.
    PlaceLost,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Entry {
    pub(super) no: u64,
    /// Os da leva quando ela passou.
    defaults: Defaults,
    rev: u64,
    pub(super) name: Option<String>,
    /// `None` enquanto se espera a resposta do leitor.
    pub(super) state: Option<CardState>,
    read: ReadMarks,
    auto: Option<Box<Entered>>,
    /// Quantas cópias a pessoa quer.
    pub(super) copies: u32,
    /// Só se perguntou porque a carta saiu antes da resposta, que ainda pode chegar.
    is_provisional: bool,
    /// O que o banco tem dela.
    stored: Option<BatchCard>,
    /// O que foi num pedido sem resposta: pode estar no banco, ou não.
    lost: Option<BatchCard>,
    writing: Option<BatchCard>,
    pub(super) error: Option<StoreError>,
    pub(super) block: Option<Block>,
    take_anyway: bool,
    /// O que o banco achou no lugar do que se esperava.
    found: Option<Found>,
}

impl Entry {
    fn new(no: u64, defaults: Defaults) -> Self {
        Self {
            no,
            defaults,
            rev: 0,
            name: None,
            state: None,
            read: ReadMarks::default(),
            auto: None,
            copies: 0,
            is_provisional: false,
            stored: None,
            lost: None,
            writing: None,
            error: None,
            block: None,
            take_anyway: false,
            found: None,
        }
    }

    fn kept(kept: KeptCard) -> Self {
        let mut entry = Self::new(kept.no, kept.card.defaults.clone());
        entry.take(kept);
        entry
    }

    /// O banco tinha outra coisa, e é ela que está na tela?
    pub(super) fn was_outdated(&self) -> bool {
        self.found == Some(Found::Other)
    }

    /// Fica como o banco a tem.
    fn take(&mut self, kept: KeptCard) {
        self.found = None;
        self.rev = kept.rev;
        self.stored = Some(kept.card.clone());
        self.show(kept.card);
    }

    fn show(&mut self, card: BatchCard) {
        self.name = card.name;
        self.state = Some(card.state);
        self.read = card.read;
        self.auto = card.auto;
        self.copies = card.copies;
        self.defaults = card.defaults;
    }

    /// O que se quer no banco. Enquanto se espera o leitor, nada.
    fn wanted(&self) -> Option<BatchCard> {
        Some(BatchCard {
            name: self.name.clone(),
            state: self.state.clone()?,
            read: self.read.clone(),
            auto: self.auto.clone(),
            copies: self.copies,
            defaults: self.defaults.clone(),
        })
    }

    pub(super) fn entered(&self) -> Option<&Entered> {
        match &self.state {
            Some(CardState::In(entered)) => Some(entered),
            _ => None,
        }
    }

    pub(super) fn question(&self) -> Option<&Question> {
        match &self.state {
            Some(CardState::Ask(question)) => Some(question),
            _ => None,
        }
    }

    /// O idioma lido ou, sem ele, o da leva.
    pub(super) fn likely_lang(&self) -> String {
        let read = self.read.lang.as_ref();
        read.unwrap_or(&self.defaults.lang).clone()
    }

    /// Falta a edição, e às vezes até o nome.
    fn ask_edition(&self) -> Question {
        Question {
            lang: Some(self.likely_lang()),
            maybe_foil: self.read.maybe_foil,
            ..question(Asked::Edition, Vec::new())
        }
    }

    /// O que cada opção da pergunta dela grava.
    pub(super) fn choices(&self, question: &Question) -> Vec<Entered> {
        let Some(old) = self.entered() else {
            return choices(question, &self.defaults);
        };
        // Corrigir não muda o que não se pediu.
        let defaults = Defaults {
            location: old.location.clone(),
            condition: old.condition,
            proxy: old.proxy,
            ..self.defaults.clone()
        };
        choices(question, &defaults)
    }

    pub(super) fn is_settled(&self) -> bool {
        // Com um pedido a caminho, o que o banco tem ainda vai mudar.
        self.writing.is_none() && self.lost.is_none() && self.stored == self.wanted()
    }

    pub(super) fn is_writing(&self) -> bool {
        self.writing.is_some()
    }

    fn asks(&self) -> bool {
        self.block.is_some() || self.question().is_some()
    }

    /// Pode ser a vizinha outra vez: falta a pessoa dizer.
    fn ask_copies(&mut self) {
        match &mut self.state {
            Some(CardState::Ask(question)) => question.repeats = 1,
            Some(CardState::In(new)) => self.state = Some(again(new)),
            _ => {}
        }
    }

    /// As impressões que ela é, ou pode ser: as lidas e a escolhida.
    fn prints(&self) -> impl Iterator<Item = &Print> {
        let now = match &self.state {
            Some(CardState::In(entered)) => std::slice::from_ref(&entered.print),
            Some(CardState::Ask(question)) => &question.prints,
            _ => &[],
        };
        self.read.prints.iter().chain(now)
    }

    /// As duas podem ser a mesma carta? Pelo nome, se de uma delas não se sabem todas as impressões.
    fn is_twin(&self, other: &Self) -> bool {
        let is_vague = |entry: &Self| entry.read.has_more || entry.prints().next().is_none();
        let has_print = self
            .prints()
            .any(|one| other.prints().any(|print| is_same_print(one, print)));
        let has_name = self.name.is_some() && self.name == other.name;
        has_print || has_name && (is_vague(self) || is_vague(other))
    }

    /// O que é dela, se a leva termina agora.
    fn fate(&self) -> Fate {
        let name = |name: &Option<String>| {
            let unread = || "carta sem nome lido".to_owned();
            name.clone().unwrap_or_else(unread)
        };
        let stored = self.stored.as_ref();
        let stored = stored.filter(|card| card.copies > 0 && self.found != Some(Found::NoLine));
        let is_open = self.lost.is_some() || self.is_writing();
        let sent = [&self.lost, &self.writing].into_iter().flatten();
        let sent = sent.filter(|card| card.copies > 0);
        let mut names: Vec<_> = stored
            .into_iter()
            .chain(sent)
            .map(|card| name(&card.name))
            .collect();
        names.dedup();
        if is_open && !names.is_empty() {
            return Fate::Unsure(names.join(" ou "));
        }
        let is_wanted = match &self.state {
            None | Some(CardState::Ask(_) | CardState::Unread) => true,
            Some(CardState::In(_)) => self.copies > 0 && self.stored != self.wanted(),
            Some(CardState::Out(_)) => false,
        };
        match stored {
            Some(card) if self.stored != self.wanted() => Fate::Unchanged(name(&card.name)),
            None if is_wanted => Fate::Out(name(&self.name)),
            _ => Fate::Settled,
        }
    }

    /// Falta algo que só a pessoa pode fazer?
    pub(super) fn needs_care(&self) -> bool {
        self.asks() || self.error.is_some() || self.state == Some(CardState::Unread)
    }

    /// Quantas cópias dela estão gravadas.
    fn stored_copies(&self) -> u32 {
        self.stored.as_ref().map_or(0, |card| card.copies)
    }

    /// O que houve com a gravação que falhou, sem o motivo.
    pub(super) fn trouble(&self) -> String {
        if self.entered().is_none() && self.stored_copies() == 0 {
            return "Isto ainda não ficou guardado.".to_owned();
        }
        let is_same = |card: &BatchCard| self.state.as_ref() == Some(&card.state);
        match (&self.stored, self.copies) {
            _ if self.lost.is_some() && self.copies == 0 => {
                "Não sei se saiu da coleção.".to_owned()
            }
            _ if self.lost.is_some() => "Não sei se foi gravada.".to_owned(),
            (Some(card), 0) if card.copies > 0 => "Não saiu da coleção.".to_owned(),
            (Some(card), _) if card.copies > 0 && !is_same(card) => {
                "A correção não foi gravada.".to_owned()
            }
            (Some(card), copies) if card.copies > 0 => {
                let stored = counted(card.copies.into(), "cópia", "cópias");
                format!("Ficou com {stored}, e não com {copies}.")
            }
            _ => "Não foi gravada.".to_owned(),
        }
    }
}

/// As cartas de uma leva que já terminou, pelo que se sabe delas.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Unsaved {
    /// Com certeza não estão na coleção.
    pub(super) out: Vec<String>,
    /// O pedido ficou sem resposta: podem estar, ou não.
    pub(super) unsure: Vec<String>,
    /// Estão, mas sem a última mudança.
    pub(super) unchanged: Vec<String>,
}

/// O que o banco tinha no lugar do que se esperava.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Found {
    /// Outra coisa, que é a que está na tela.
    Other,
    /// Nada: a linha dela já não existe.
    NoLine,
}

/// De onde veio a edição que a pessoa escolheu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Picked {
    /// Das opções da própria pergunta.
    Option,
    /// O acabamento, com a edição já certa.
    Finish,
    /// De todas as edições, ou da busca, que não dizem que ela pode ser a mesma.
    Search,
}

/// O que é de uma carta, se a leva termina agora. O nome é o da que está no banco, ou pode estar, e
/// não o da que se pediu depois.
enum Fate {
    Settled,
    Out(String),
    Unsure(String),
    Unchanged(String),
}

/// Terminar a leva, que é do banco: a tela pode fechar antes da resposta.
#[derive(Clone, Debug, PartialEq, Eq)]
enum End {
    Waiting,
    /// A resposta não veio: pode ter terminado, ou não.
    Unsure,
    /// O mesmo, e já se pergunta de novo.
    Asking,
    /// Ela já tinha terminado, por outra janela.
    Over,
    Failed(StoreError),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Batch {
    /// Quantas terminaram antes desta. A tela aberta reabre a câmera quando isto muda, tenha ou não
    /// sido ela que pediu o fim.
    turn: u32,
    /// Vazio enquanto o banco não a entregou.
    id: String,
    defaults: Defaults,
    /// Falta dizer para onde vão as próximas.
    is_place_lost: bool,
    /// O número da última carta de quando o leitor abriu: a conta dele recomeça.
    base: u64,
    /// Em ordem de número.
    entries: Vec<Entry>,
    /// O fim que se pediu ao banco.
    end: Option<End>,
    /// Os padrões novos esperam o banco. Até ele responder, valem os de antes, e nada se lê.
    is_saving_defaults: bool,
    /// O que espera a pessoa, na ordem em que se pergunta. A primeira está na tela, e só sai
    /// respondida ou deixada para depois.
    queue: Vec<u64>,
    /// As leituras que só repetiram uma pergunta já feita, e a carta dela.
    repeated: BTreeMap<u64, u64>,
}

impl Batch {
    pub(super) fn turn(&self) -> u32 {
        self.turn
    }

    pub(super) fn is_loaded(&self) -> bool {
        !self.id.is_empty()
    }

    /// O que o banco tinha guardado. Devolve as que mudaram com isso, para gravar.
    pub(super) fn load(&mut self, kept: KeptBatch) -> Vec<u64> {
        self.id = kept.id;
        self.entries = kept.cards.into_iter().map(Entry::kept).collect();
        self.defaults = kept.defaults;
        self.is_place_lost = kept.is_place_lost;
        self.entries.sort_by_key(|entry| entry.no);
        self.queue.clear();
        let mut changed = Vec::new();
        for at in 0..self.entries.len() {
            // Era a mesma de uma que não chegou ao banco: sem perguntar, a carta se perderia.
            let is_lone = self.entries[at].state == Some(CardState::Out(Out::Same))
                && !self.has_twin(at, true);
            let entry = &mut self.entries[at];
            let no = entry.no;
            if is_lone {
                entry.state = Some(CardState::Ask(Question {
                    prints: entry.read.prints.clone(),
                    repeats: 1,
                    ..entry.ask_edition()
                }));
                changed.push(no);
            }
            self.enqueue(no);
        }
        self.start_count();
        changed
    }

    /// Manda os padrões novos ao banco. Devolve de que leva.
    pub(super) fn begin_defaults(&mut self) -> String {
        self.is_saving_defaults = true;
        self.id.clone()
    }

    pub(super) fn is_saving_defaults(&self) -> bool {
        self.is_saving_defaults
    }

    pub(super) fn defaults(&self) -> &Defaults {
        &self.defaults
    }

    pub(super) fn is_place_lost(&self) -> bool {
        self.is_place_lost
    }

    /// A leva que vem depois desta: o mesmo lugar, e a promessa e a edição travada não passam.
    pub(super) fn following(&self) -> Self {
        Self {
            turn: self.turn + 1,
            defaults: Defaults {
                no_promos: false,
                set: None,
                ..self.defaults.clone()
            },
            ..Self::default()
        }
    }

    /// O banco aceitou os padrões novos. Valem para as próximas e para o local das que ficaram sem
    /// ele, que são as devolvidas.
    pub(super) fn set_defaults(&mut self, defaults: &Defaults) -> Vec<u64> {
        self.defaults = defaults.clone();
        self.is_place_lost = false;
        let mut freed = Vec::new();
        for entry in &mut self.entries {
            if entry.block == Some(Block::PlaceLost) {
                entry.block = None;
                entry.defaults.location.clone_from(&defaults.location);
                if let Some(CardState::In(entered)) = &mut entry.state {
                    entered.location.clone_from(&defaults.location);
                }
                freed.push(entry.no);
            }
        }
        self.queue.retain(|no| !freed.contains(no));
        freed
    }

    /// A resposta do banco aos padrões desta leva: a de outra não toca nesta.
    pub(super) fn answered_defaults(
        &mut self,
        id: &str,
        defaults: &Defaults,
        answer: &Result<(), StoreError>,
    ) -> Vec<u64> {
        if self.id != id {
            return Vec::new();
        }
        self.is_saving_defaults = false;
        match answer {
            Ok(()) => return self.set_defaults(defaults),
            Err(StoreError::Invalid(_)) => self.found_over(),
            Err(_) => {}
        }
        Vec::new()
    }

    /// O leitor vai contar do começo. A leva é a mesma.
    pub(super) fn start_count(&mut self) {
        let seen = self.entries.last().map_or(0, |entry| entry.no);
        let repeated = self.repeated.last_key_value().map_or(0, |(no, _)| *no);
        self.base = seen.max(repeated);
    }

    /// Ninguém mais espera resposta. Devolve as que mudaram com isso.
    pub(super) fn leave(&mut self) -> Vec<u64> {
        let waiting = self.entries.iter().filter(|entry| entry.state.is_none());
        let waiting: Vec<u64> = waiting.map(|entry| entry.no).collect();
        for no in &waiting {
            self.give_up(*no);
        }
        waiting
    }

    /// Fica com o que se leu da carta: o nome vira pergunta de edição.
    fn give_up(&mut self, no: u64) {
        if let Some(entry) = self.get_mut(no)
            && entry.state.is_none()
        {
            entry.is_provisional = true;
            entry.state = Some(if entry.name.is_some() {
                CardState::Ask(entry.ask_edition())
            } else {
                CardState::Unread
            });
            self.enqueue(no);
        }
    }

    fn enqueue(&mut self, no: u64) {
        let asks = self.get(no).is_some_and(Entry::asks);
        if !asks {
            self.queue.retain(|queued| *queued != no);
        } else if !self.queue.contains(&no) {
            self.queue.push(no);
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
                let entry = Entry::new(no, self.defaults.clone());
                self.entries.insert(at, entry);
                at
            }
        }
    }

    pub(super) fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// A da câmera, ou a última que passou.
    pub(super) fn current(&self) -> Option<&Entry> {
        self.entries.last()
    }

    pub(super) fn is_current(&self, reading: u64) -> bool {
        let no = self.base + reading;
        let no = self.repeated.get(&no).unwrap_or(&no);
        self.current().is_some_and(|entry| entry.no == *no)
    }

    /// A pergunta que está na tela.
    pub(super) fn asking(&self) -> Option<u64> {
        self.queue.first().copied()
    }

    pub(super) fn question_count(&self) -> usize {
        self.queue.len()
    }

    /// Quantas cartas pedem algo além de resposta: as que não se gravaram e as que não se leram.
    pub(super) fn problem_count(&self) -> usize {
        let open = self.entries.iter();
        open.filter(|entry| entry.error.is_some() || entry.needs_care() && !entry.asks())
            .count()
    }

    /// Manda a pergunta para o fim da fila.
    pub(super) fn put_off(&mut self, no: u64) {
        if self.queue.contains(&no) {
            self.queue.retain(|queued| *queued != no);
            self.queue.push(no);
        }
    }

    /// Traz a pergunta para a tela.
    pub(super) fn bring(&mut self, no: u64) {
        if self.queue.contains(&no) {
            self.queue.retain(|queued| *queued != no);
            self.queue.insert(0, no);
        }
    }

    /// O lugar da carta na leva, e o nome da que veio antes.
    pub(super) fn place(&self, no: u64) -> Option<(usize, Option<&str>)> {
        let at = self.entries.iter().position(|entry| entry.no == no)?;
        let before = self.entries[..at].last();
        Some((at + 1, before.and_then(|entry| entry.name.as_deref())))
    }

    /// As outras que a tela mostra debaixo desta, da mais nova para a mais velha: as que falharam,
    /// as que se gravam e as duas últimas que se resolveram. As perguntas esperam na fila.
    pub(super) fn others(&self, shown: Option<u64>) -> Vec<u64> {
        let mut settled = 0;
        let others = self.entries.iter().rev();
        let others = others.filter(|entry| Some(entry.no) != shown && !entry.asks());
        let shown = others.filter(|entry| {
            if entry.needs_care() || entry.is_writing() {
                return true;
            }
            if entry.state.is_none() {
                return false;
            }
            settled += 1;
            settled <= 2
        });
        shown.map(|entry| entry.no).collect()
    }

    /// Quantas cópias estão gravadas.
    pub(super) fn count(&self) -> u32 {
        self.entries.iter().map(Entry::stored_copies).sum()
    }

    pub(crate) fn is_writing(&self) -> bool {
        self.entries.iter().any(Entry::is_writing)
    }

    /// Nada pede a pessoa nem espera o banco: a leva pode terminar.
    pub(super) fn can_finish(&self) -> bool {
        let is_done =
            |entry: &Entry| entry.state.is_some() && entry.is_settled() && !entry.needs_care();
        !self.entries.is_empty() && self.entries.iter().all(is_done)
    }

    /// Daqui até a resposta, nada muda nela.
    pub(super) fn begin_end(&mut self) -> Option<String> {
        self.end = Some(match self.end {
            Some(End::Unsure) => End::Asking,
            None | Some(End::Failed(_)) if self.can_finish() => End::Waiting,
            _ => return None,
        });
        Some(self.id.clone())
    }

    /// Terminando, ou já terminada: nada se lê nem se corrige.
    pub(super) fn is_ending(&self) -> bool {
        !matches!(self.end, None | Some(End::Failed(_)))
    }

    /// A tela parou, porque não se sabe se a leva terminou ou porque já tinha terminado?
    pub(super) fn is_stuck(&self) -> bool {
        self.is_ending() && self.end != Some(End::Waiting)
    }

    /// Presa, com `true` se já se sabe que ela terminou. Uma resposta atrasada pode dizê-lo depois.
    pub(super) fn stuck(&self) -> Option<bool> {
        self.is_stuck().then(|| self.is_over())
    }

    pub(super) fn is_asking_end(&self) -> bool {
        self.end == Some(End::Asking)
    }

    pub(super) fn is_over(&self) -> bool {
        self.end == Some(End::Over)
    }

    /// O banco disse que ela já terminou.
    pub(super) fn found_over(&mut self) {
        self.end = Some(End::Over);
    }

    /// O que não chegou ao banco, ou pode não ter chegado.
    pub(super) fn unsaved(&self) -> Unsaved {
        let mut unsaved = Unsaved::default();
        for entry in &self.entries {
            match entry.fate() {
                Fate::Settled => {}
                Fate::Out(name) => unsaved.out.push(name),
                Fate::Unsure(name) => unsaved.unsure.push(name),
                Fate::Unchanged(name) => unsaved.unchanged.push(name),
            }
        }
        unsaved
    }

    /// Por que não terminou.
    pub(super) fn end_error(&self) -> Option<&StoreError> {
        match &self.end {
            Some(End::Failed(error)) => Some(error),
            _ => None,
        }
    }

    pub(super) fn forget_end_error(&mut self) {
        self.end.take_if(|end| matches!(end, End::Failed(_)));
    }

    /// A resposta do fim desta leva. Diz se ela terminou: a de outra não toca nesta.
    pub(super) fn ended(&mut self, id: &str, answer: Result<(), StoreError>) -> bool {
        if self.id != id || !self.is_ending() {
            return false;
        }
        match answer {
            Ok(()) => *self = self.following(),
            // Se uma vez não se soube, a recusa de agora não diz o que houve antes.
            Err(error) if self.is_asking_end() || is_unsure(&error) => {
                self.end = Some(End::Unsure);
            }
            Err(error) => self.end = Some(End::Failed(error)),
        }
        !self.is_loaded()
    }

    /// O leitor conta do 1, e a leitura que só repetiu uma pergunta já está nela.
    fn is_news(&self, reading: u64) -> bool {
        reading > 0 && !self.repeated.contains_key(&(self.base + reading))
    }

    pub(super) fn named(&mut self, reading: u64, name: String) -> Option<u64> {
        if !self.is_news(reading) {
            return None;
        }
        let at = self.at(reading);
        let entry = &mut self.entries[at];
        let is_open = entry.state.is_none() || entry.is_provisional;
        if !is_open || entry.name.is_some() {
            return None;
        }
        entry.name = Some(name);
        // A que saiu sem nada lido: agora falta só a edição.
        if entry.state.take().is_some() {
            let no = entry.no;
            self.give_up(no);
            return Some(no);
        }
        None
    }

    /// O leitor acha que esta leitura é a volta da outra. Só vale antes da decisão dela.
    pub(super) fn back(&mut self, reading: u64, of: u64) {
        if !self.is_news(reading) || of == 0 || of >= reading {
            return;
        }
        let of = self.base + of;
        let of = self.repeated.get(&of).copied().unwrap_or(of);
        let at = self.at(reading);
        let entry = &mut self.entries[at];
        if entry.state.is_none() || entry.is_provisional {
            entry.read.back_of = Some(of);
        }
    }

    /// Devolve o número da carta, se isto mudou algo nela.
    pub(super) fn gone(&mut self, reading: u64) -> Option<u64> {
        if !self.is_news(reading) {
            return None;
        }
        let no = self.base + reading;
        self.get(no).filter(|entry| entry.state.is_none())?;
        self.give_up(no);
        Some(no)
    }

    /// A resposta final. Devolve o número da carta que mudou: a que já se resolveu não muda por
    /// uma resposta repetida, e a pergunta que a pessoa pode estar lendo também não.
    pub(super) fn decide(&mut self, reading: u64, decision: Decision) -> Option<u64> {
        if !decision.is_final || !self.is_news(reading) {
            return None;
        }
        let at = self.at(reading);
        let entry = &mut self.entries[at];
        let is_open = matches!(entry.state, None | Some(CardState::Unread)) || entry.is_provisional;
        if !is_open {
            return None;
        }
        // A que o banco já pode ter como pergunta, e a que está aberta na tela, seguem por si.
        let is_free = entry.stored.is_none()
            && entry.lost.is_none()
            && !entry.is_writing()
            && !entry.is_provisional;
        let read = ReadMarks {
            back_of: entry.read.back_of,
            ..marks(&decision)
        };
        let is_same_read = entry.read == read;
        entry.read = read;
        let (name, mut state) = judge(decision, &entry.defaults);
        // Com cartas diferentes entre as opções, nem o nome que se leu antes é certo.
        let name = name.or_else(|| {
            let is_unread = state == CardState::Unread;
            is_unread.then(|| entry.name.clone())?
        });
        if state == CardState::Unread && name.is_some() {
            // Do nome se sabe: falta só a edição.
            state = CardState::Ask(entry.ask_edition());
        }
        let is_unread = state == CardState::Unread && entry.state == Some(CardState::Unread);
        if is_unread && is_same_read {
            return None;
        }
        let no = entry.no;
        entry.is_provisional = false;
        entry.name = name;
        entry.state = Some(state);
        if self.has_twin(at, true) {
            if is_free && let Some(twin) = self.join(at) {
                return Some(twin);
            }
            self.entries[at].ask_copies();
        }
        let entry = &mut self.entries[at];
        if let Some(entered) = entry.entered().cloned() {
            entry.copies = 1;
            entry.auto = Some(Box::new(entered));
        }
        self.enqueue(no);
        Some(no)
    }

    /// A pergunta da que passou logo antes já é a desta? Conta mais uma vez nela, e devolve o número
    /// dela.
    fn join(&mut self, at: usize) -> Option<u64> {
        let new = self.entries[at].entered()?;
        let before = self.entries[..at].iter().rposition(is_seen)?;
        if !is_repeat(&self.entries[before], new) {
            return None;
        }
        let Some(CardState::Ask(old)) = &mut self.entries[before].state else {
            return None;
        };
        old.repeats += 1;
        let (no, twin) = (self.entries[at].no, self.entries[before].no);
        self.entries.remove(at);
        self.queue.retain(|queued| *queued != no);
        self.repeated.insert(no, twin);
        Some(twin)
    }

    /// A carta de que o leitor acha que esta é a volta. A que era a mesma de outra leva à outra.
    fn pointed(&self, at: usize) -> Option<&Entry> {
        let of = self.entries[at].read.back_of?;
        let to = self.entries.binary_search_by_key(&of, |entry| entry.no);
        let until = self.entries.get(..=to.ok()?)?;
        until.iter().rev().find(|one| is_seen(one))
    }

    /// Esta carta pode ser uma das que passaram logo antes ou logo depois, ou a que o leitor
    /// indicou? Entre as iguais, só uma entra sem perguntar: por isso a de depois só conta se não
    /// faz ela mesma essa pergunta.
    ///
    /// Com `with_out`, conta também a de antes que ficou de fora. Sem isso, só a que está ou pode
    /// ficar na leva.
    fn has_twin(&self, at: usize, with_out: bool) -> bool {
        let is_twin = |other: &&Entry| self.entries[at].is_twin(other);
        let before = self.entries[..at].iter().rev().filter(|one| is_seen(one));
        let after = self.entries[at + 1..].iter().filter(|one| is_seen(one));
        let is_kept = |one: &Entry| !matches!(one.state, Some(CardState::Out(_)));
        let mut before = before.take_while(is_twin);
        let mut after = after.take_while(is_twin);
        let no = self.entries[at].no;
        let back = self.entries[at + 1..].iter();
        let mut back = back.filter(|one| one.read.back_of == Some(no) && is_twin(one));
        let is_sure = |one: &Entry| match &one.state {
            Some(CardState::In(_)) => true,
            Some(CardState::Ask(question)) => question.repeats == 0,
            _ => false,
        };
        let pointed = self.pointed(at).filter(is_twin);
        pointed.is_some_and(|one| with_out || is_kept(one))
            || before.any(|one| with_out || is_kept(one))
            || after.any(is_sure)
            || back.any(is_sure)
    }

    /// A vizinha igual a esta ainda está na leva? Sem ela, não há de quem ser a repetida.
    pub(super) fn is_repeated(&self, no: u64) -> bool {
        let at = self.entries.binary_search_by_key(&no, |entry| entry.no);
        at.is_ok_and(|at| self.has_twin(at, false))
    }

    pub(super) fn add_one(&mut self, no: u64) {
        if let Some(entry) = self.get_mut(no)
            && entry.entered().is_some()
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
            && entry.entered().is_some()
            && entry.copies == 0
        {
            entry.copies = 1;
        }
    }

    /// Corrigir para esta edição deixa em dúvida o acabamento: o de agora não existe nela, ou ela
    /// não saiu comum e tem mais de um.
    pub(super) fn needs_finish(&self, no: u64, entered: &Entered) -> bool {
        let Some(entry) = self.get(no) else {
            return false;
        };
        let has = finishes(&entered.print);
        entry.entered().is_some_and(|old| {
            let is_sure = is_sure(&entered.print, &entry.defaults, entry.read.maybe_foil);
            if old.print.name != entered.print.name {
                // O de outra carta não diz nada desta.
                return !is_sure;
            }
            let is_vague = !has.contains(&CardFinish::Nonfoil) && !is_sure;
            has.len() > 1 && (!has.contains(&old.finish) || is_vague)
        })
    }

    /// A pessoa escolheu a edição: responde à pergunta, ou corrige a que já entrou, com as mesmas
    /// cópias.
    pub(super) fn pick(&mut self, no: u64, entered: Entered, by: Picked) {
        let at = self.entries.binary_search_by_key(&no, |entry| entry.no);
        let Ok(at) = at else {
            return;
        };
        let entry = &mut self.entries[at];
        entry.is_provisional = false;
        entry.name = Some(entered.print.name.clone());
        // A que não se leu, achada pela busca, responde às mesmas perguntas.
        let old = match &entry.state {
            Some(CardState::Ask(old)) => old.clone(),
            Some(CardState::In(_)) => {
                entry.state = Some(CardState::In(Box::new(entered)));
                self.enqueue(no);
                return;
            }
            _ => entry.ask_edition(),
        };
        let mut offered = old.prints.iter();
        let is_offered = offered.any(|print| is_same_print(print, &entered.print));
        let is_sure = is_sure(&entered.print, &entry.defaults, old.maybe_foil);
        let mut question = Question {
            asked: Asked::Finish,
            prints: vec![entered.print.clone()],
            // Quem escolheu a edição ali viu que ela podia ser a mesma.
            repeats: if by == Picked::Option { 0 } else { old.repeats },
            finish: None,
            ..old
        };
        entry.state = Some(CardState::Ask(question.clone()));
        if question.repeats == 0 && !is_offered && self.has_twin(at, true) {
            question.repeats = 1;
        }
        let is_counted =
            question.repeats == 0 || question.repeats == 1 && !self.has_twin(at, false);
        let is_finished = is_sure || by == Picked::Finish;
        let entry = &mut self.entries[at];
        entry.state = Some(if is_finished && is_counted {
            entry.copies = 1;
            CardState::In(Box::new(entered))
        } else {
            if is_finished {
                question.asked = Asked::Again;
                question.finish = Some(entered.finish);
            }
            CardState::Ask(question)
        });
        self.enqueue(no);
    }

    /// Quantas das vezes em que a vizinha foi vista de novo eram outra cópia.
    pub(super) fn count_again(&mut self, no: u64, copies: u32) {
        let at = self.entries.binary_search_by_key(&no, |entry| entry.no);
        let has_twin = at.is_ok_and(|at| self.has_twin(at, false));
        let Some(entry) = self.get_mut(no) else {
            return;
        };
        let entered = entry.question().and_then(|question| {
            let is_again = question.asked == Asked::Again;
            is_again.then(|| entry.choices(question).into_iter().next())?
        });
        let Some(entered) = entered else {
            return;
        };
        entry.is_provisional = false;
        entry.copies = copies;
        entry.state = Some(if copies == 0 {
            // Sem a vizinha, não há de quem ser a mesma.
            CardState::Out(if has_twin { Out::Same } else { Out::Dropped })
        } else {
            CardState::In(Box::new(entered))
        });
        self.enqueue(no);
    }

    /// Deixa de fora a que não entrou.
    pub(super) fn drop_card(&mut self, no: u64, why: Out) {
        if let Some(entry) = self.get_mut(no)
            && entry.entered().is_none()
        {
            entry.is_provisional = false;
            entry.state = Some(CardState::Out(why));
        }
        self.enqueue(no);
    }

    /// A resposta a quem mexeu na linha da coleção: tirar assim mesmo, ou deixar como está.
    pub(super) fn unblock(&mut self, no: u64, take_anyway: bool) {
        if let Some(entry) = self.get_mut(no)
            && entry.block.take().is_some()
        {
            entry.take_anyway = take_anyway;
            if !take_anyway && let Some(stored) = entry.stored.clone() {
                entry.show(stored);
            }
        }
        self.enqueue(no);
    }

    /// O pedido que falta mandar desta carta. Um por vez: o que mudar no meio vai no seguinte.
    pub(super) fn next_write(&mut self, no: u64) -> Option<Keep> {
        let batch = self.id.clone();
        let entry = self.get_mut(no)?;
        if entry.is_writing() || entry.block.is_some() {
            return None;
        }
        entry.error = None;
        // A permissão é para este pedido, e o seguinte pergunta de novo.
        let take_anyway = mem::take(&mut entry.take_anyway);
        if entry.is_settled() {
            return None;
        }
        let card = entry.wanted()?;
        entry.writing = Some(card.clone());
        if entry.was_outdated() {
            entry.found = None;
        }
        Some(Keep {
            batch,
            no,
            rev: entry.rev,
            card,
            take_anyway,
        })
    }

    /// A resposta do banco. Diz se há mais o que mandar.
    pub(super) fn wrote(&mut self, no: u64, answer: Result<Kept, StoreError>) -> bool {
        let Some(entry) = self.get_mut(no) else {
            return false;
        };
        let Some(sent) = entry.writing.take() else {
            return false;
        };
        let has_more = match answer {
            Ok(Kept::Done { rev }) => {
                entry.rev = rev;
                entry.stored = Some(sent);
                entry.lost = None;
                entry.found = None;
                !entry.is_settled()
            }
            Ok(Kept::Outdated(kept)) => {
                let is_ours = entry.lost.take().is_some_and(|lost| lost == kept.card);
                if is_ours {
                    // Era o pedido sem resposta, que entrou. O de agora continua valendo.
                    entry.rev = kept.rev;
                    entry.stored = Some(kept.card);
                    !entry.is_settled()
                } else {
                    entry.take(*kept);
                    entry.found = Some(Found::Other);
                    false
                }
            }
            Ok(Kept::LineTouched { copies }) => {
                entry.lost = None;
                entry.block = Some(Block::Touched(copies));
                false
            }
            Ok(Kept::PlaceLost) => {
                entry.lost = None;
                entry.block = Some(Block::PlaceLost);
                false
            }
            Ok(Kept::LineGone) => {
                entry.lost = None;
                entry.block = Some(Block::Gone);
                entry.found = Some(Found::NoLine);
                false
            }
            Ok(Kept::Closed) => {
                // O pedido de antes, sem resposta, pode ter entrado.
                self.found_over();
                false
            }
            Err(error) => {
                if is_unsure(&error) {
                    entry.lost = Some(sent);
                }
                if !entry.is_settled() {
                    entry.error = Some(error);
                }
                false
            }
        };
        self.enqueue(no);
        has_more
    }
}

/// O que se responde a quantas cópias são. Nenhuma está sempre entre elas.
pub(super) fn copy_counts(times: u32) -> Vec<u32> {
    if times == 1 {
        vec![1, 0]
    } else {
        (0..=times).collect()
    }
}

fn question(asked: Asked, prints: Vec<Print>) -> Question {
    Question {
        asked,
        prints,
        lang: None,
        maybe_foil: false,
        finish: None,
        repeats: 0,
    }
}

/// O que se guarda da leitura, seja qual for a resposta.
fn marks(decision: &Decision) -> ReadMarks {
    let (prints, has_more) = match &decision.outcome {
        Outcome::Enter(print) => (vec![(**print).clone()], false),
        Outcome::AskPrint { prints, has_more } => (prints.clone(), *has_more),
        Outcome::AskFinish { prints } => (prints.to_vec(), false),
        _ => (Vec::new(), false),
    };
    ReadMarks {
        lang: decision.lang.as_ref().map(|read| read.lang.clone()),
        maybe_foil: decision.maybe_foil,
        prints,
        has_more,
        back_of: None,
    }
}

fn is_same_print(one: &Print, other: &Print) -> bool {
    (&one.name, &one.set, &one.number) == (&other.name, &other.set, &other.number)
}

/// A que nem o nome se leu pode ter sido a mão na frente, e não separa duas. A que era a mesma
/// também não.
fn is_seen(entry: &Entry) -> bool {
    let is_read = entry.name.is_some() || !entry.read.prints.is_empty();
    is_read && entry.state != Some(CardState::Out(Out::Same))
}

/// A resposta dela vale para as duas: têm de entrar iguais.
fn is_repeat(other: &Entry, new: &Entered) -> bool {
    let question = other.question();
    let old = question.filter(|old| old.asked == Asked::Again);
    let old = old.and_then(|old| other.choices(old).into_iter().next());
    old.is_some_and(|old| is_equal(&old, new))
}

/// As duas entram na mesma linha da coleção? O idioma que não se leu é o inglês.
fn is_equal(one: &Entered, other: &Entered) -> bool {
    let lang = |entered: &Entered| entered.lang.clone().unwrap_or_else(|| ENGLISH.to_owned());
    let kept = |entered: &Entered| {
        (
            entered.finish,
            entered.condition,
            entered.proxy,
            entered.location.clone(),
        )
    };
    is_same_print(&one.print, &other.print) && lang(one) == lang(other) && kept(one) == kept(other)
}

fn again(entered: &Entered) -> CardState {
    let mut question = question(Asked::Again, vec![entered.print.clone()]);
    question.repeats = 1;
    question.lang.clone_from(&entered.lang);
    question.finish = Some(entered.finish);
    CardState::Ask(question)
}

/// Em que acabamentos a impressão saiu. Sem saber, só comum.
fn finishes(print: &Print) -> Vec<CardFinish> {
    if print.finishes.is_empty() {
        vec![CardFinish::Nonfoil]
    } else {
        print.finishes.clone()
    }
}

/// O índice tem o id desta impressão neste idioma? Sem ele não há o que gravar.
fn has_lang(print: &Print, lang: &str) -> bool {
    let mut langs = print.langs.iter();
    lang == ENGLISH || langs.any(|known| known.lang == lang && known.id.is_some())
}

/// O acabamento, para quem não perguntar: o da leva, se a impressão saiu nele.
fn likely(print: &Print, defaults: &Defaults) -> CardFinish {
    let finishes = finishes(print);
    let wanted = defaults.finish.unwrap_or(CardFinish::Nonfoil);
    if finishes.contains(&wanted) {
        wanted
    } else {
        finishes[0]
    }
}

/// Dá para gravar o acabamento sem perguntar? Com a estrela lida, a comum não é certa, nem qual dos
/// brilhantes ela é.
fn is_sure(print: &Print, defaults: &Defaults, maybe_foil: bool) -> bool {
    let finishes = finishes(print);
    let is_wanted = defaults.finish.is_some_and(|wanted| {
        let shiny = finishes.iter().filter(|one| **one != CardFinish::Nonfoil);
        let is_clear = !maybe_foil || wanted != CardFinish::Nonfoil && shiny.count() == 1;
        finishes.contains(&wanted) && is_clear
    });
    finishes.len() == 1 || is_wanted
}

/// O que entrou é a carta deste nome?
pub(super) fn is_of(entered: &Entered, name: Option<&str>) -> bool {
    Some(&*entered.print.name) == name
}

/// A mesma edição, em cada acabamento que ela tem.
pub(super) fn every_finish(entered: &Entered) -> Vec<Entered> {
    let each = finishes(&entered.print).into_iter().map(|finish| Entered {
        finish,
        ..entered.clone()
    });
    each.collect()
}

/// Nos outros acabamentos que ela tem.
pub(super) fn other_finishes(entered: &Entered) -> Vec<Entered> {
    let mut others = every_finish(entered);
    others.retain(|other| other.finish != entered.finish);
    others
}

/// O que cada opção da pergunta grava. A que não se conhece no idioma lido vai em inglês, e a tela
/// o diz.
pub(super) fn choices(question: &Question, defaults: &Defaults) -> Vec<Entered> {
    let entered = |print: &Print, finish| {
        let lang = question.lang.clone();
        let lang = lang.map(|lang| {
            if has_lang(print, &lang) {
                lang
            } else {
                ENGLISH.to_owned()
            }
        });
        Entered {
            print: print.clone(),
            finish,
            lang,
            condition: defaults.condition,
            proxy: defaults.proxy,
            location: defaults.location.clone(),
        }
    };
    let prints = question.prints.iter();
    if question.asked == Asked::Finish {
        let each = prints.flat_map(|print| {
            let finishes = finishes(print).into_iter();
            finishes.map(move |finish| entered(print, finish))
        });
        return each.collect();
    }
    prints
        .map(|print| {
            let finish = question.finish;
            entered(print, finish.unwrap_or_else(|| likely(print, defaults)))
        })
        .collect()
}

/// O nome, se a resposta o traz, e o que fazer.
fn judge(decision: Decision, defaults: &Defaults) -> (Option<String>, CardState) {
    let Decision {
        outcome,
        lang,
        maybe_foil,
        maybe_token,
        ..
    } = decision;
    let lang = lang.map_or_else(|| defaults.lang.clone(), |read| read.lang);
    let lang = Some(lang);
    let ask = |asked, prints| {
        CardState::Ask(Question {
            lang: lang.clone(),
            maybe_foil,
            ..question(asked, prints)
        })
    };
    match outcome {
        Outcome::Enter(print) => {
            let name = Some(print.name.clone());
            let state = if maybe_token {
                ask(Asked::Token, vec![*print])
            } else if !is_sure(&print, defaults, maybe_foil) {
                ask(Asked::Finish, vec![*print])
            } else if lang.as_ref().is_some_and(|lang| !has_lang(&print, lang)) {
                // Em inglês, só com a pessoa sabendo.
                ask(Asked::Edition, vec![*print])
            } else {
                let question = Question {
                    lang: lang.clone(),
                    ..question(Asked::Edition, vec![*print])
                };
                let entered = choices(&question, defaults).into_iter().next();
                entered.map_or(CardState::Unread, |entered| {
                    CardState::In(Box::new(entered))
                })
            };
            (name, state)
        }
        Outcome::AskPrint { prints, .. } => {
            let name = prints.first().map(|print| print.name.clone());
            // Edições de cartas diferentes: nem o nome é certo.
            let is_one = prints.windows(2).all(|two| two[0].name == two[1].name);
            let asked = if maybe_token {
                Asked::Token
            } else {
                Asked::Edition
            };
            (name.filter(|_| is_one), ask(asked, prints))
        }
        Outcome::AskFinish { prints } => {
            let [mut common, foil] = *prints;
            // A foil tem número à parte: a comum não pode oferecer "Foil" também.
            common.finishes = vec![CardFinish::Nonfoil];
            let name = common.name.clone();
            (Some(name), ask(Asked::Finish, vec![common, foil]))
        }
        // Só do modo do nome, que esta tela não pede.
        Outcome::EnterCard(card) => (Some(card.name), ask(Asked::Edition, Vec::new())),
        Outcome::AskCard { .. } | Outcome::NoAnswer => (None, CardState::Unread),
    }
}

#[cfg(test)]
mod tests;
