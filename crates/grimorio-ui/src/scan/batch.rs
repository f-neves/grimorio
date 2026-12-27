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
    /// O banco tinha outra coisa, e é ela que está na tela.
    pub(super) was_outdated: bool,
}

impl Entry {
    fn new(no: u64, defaults: Defaults) -> Self {
        Self {
            no,
            defaults,
            rev: 0,
            name: None,
            state: None,
            auto: None,
            copies: 0,
            is_provisional: false,
            stored: None,
            lost: None,
            writing: None,
            error: None,
            block: None,
            take_anyway: false,
            was_outdated: false,
        }
    }

    fn kept(kept: KeptCard, defaults: Defaults) -> Self {
        let mut entry = Self::new(kept.no, defaults);
        entry.take(kept);
        entry
    }

    /// Fica como o banco a tem.
    fn take(&mut self, kept: KeptCard) {
        self.rev = kept.rev;
        self.stored = Some(kept.card.clone());
        self.show(kept.card);
    }

    fn show(&mut self, card: BatchCard) {
        self.name = card.name;
        self.state = Some(card.state);
        self.auto = card.auto;
        self.copies = card.copies;
    }

    /// O que se quer no banco. Enquanto se espera o leitor, nada.
    fn wanted(&self) -> Option<BatchCard> {
        Some(BatchCard {
            name: self.name.clone(),
            state: self.state.clone()?,
            auto: self.auto.clone(),
            copies: self.copies,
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

    /// O que cada opção da pergunta dela grava.
    pub(super) fn choices(&self, question: &Question) -> Vec<Entered> {
        choices(question, &self.defaults)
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

/// Terminar a leva, que é do banco: a tela pode fechar antes da resposta.
#[derive(Clone, Debug, PartialEq, Eq)]
enum End {
    Waiting,
    Failed(StoreError),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Batch {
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
    /// O que espera a pessoa, na ordem em que se pergunta. A primeira está na tela, e só sai
    /// respondida ou deixada para depois.
    queue: Vec<u64>,
    /// As leituras que só repetiram uma pergunta já feita, e a carta dela.
    repeated: BTreeMap<u64, u64>,
}

impl Batch {
    pub(super) fn id(&self) -> &str {
        &self.id
    }

    pub(super) fn is_loaded(&self) -> bool {
        !self.id.is_empty()
    }

    /// O que o banco tinha guardado.
    pub(super) fn load(&mut self, kept: KeptBatch) {
        self.id = kept.id;
        let entry = |card| Entry::kept(card, kept.defaults.clone());
        self.entries = kept.cards.into_iter().map(entry).collect();
        self.defaults = kept.defaults;
        self.is_place_lost = kept.is_place_lost;
        self.entries.sort_by_key(|entry| entry.no);
        self.queue.clear();
        for at in 0..self.entries.len() {
            self.enqueue(self.entries[at].no);
        }
        self.start_count();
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
            defaults: Defaults {
                no_promos: false,
                set: None,
                ..self.defaults.clone()
            },
            ..Self::default()
        }
    }

    /// O banco aceitou os padrões novos. Valem para as próximas, para a que ainda se lê e para as
    /// que ficaram sem lugar, que são as devolvidas.
    pub(super) fn set_defaults(&mut self, defaults: &Defaults) -> Vec<u64> {
        self.defaults = defaults.clone();
        self.is_place_lost = false;
        let mut freed = Vec::new();
        for entry in &mut self.entries {
            if entry.state.is_none() {
                entry.defaults = defaults.clone();
            }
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
                CardState::Ask(question(Asked::Edition, Vec::new()))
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

    pub(super) fn is_writing(&self) -> bool {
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
        if self.is_ending() || !self.can_finish() {
            return None;
        }
        self.end = Some(End::Waiting);
        Some(self.id.clone())
    }

    pub(super) fn is_ending(&self) -> bool {
        self.end == Some(End::Waiting)
    }

    /// Por que não terminou.
    pub(super) fn end_error(&self) -> Option<&StoreError> {
        match &self.end {
            Some(End::Failed(error)) => Some(error),
            _ => None,
        }
    }

    pub(super) fn forget_end_error(&mut self) {
        self.end.take_if(|end| *end != End::Waiting);
    }

    /// A resposta do fim desta leva. Diz se ela terminou: a de outra não toca nesta.
    pub(super) fn ended(&mut self, id: &str, answer: Result<(), StoreError>) -> bool {
        if self.id != id || !self.is_ending() {
            return false;
        }
        match answer {
            Ok(()) => *self = self.following(),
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
        let entry = &self.entries[at];
        let is_open = matches!(entry.state, None | Some(CardState::Unread)) || entry.is_provisional;
        if !is_open {
            return None;
        }
        let (name, mut state) = judge(decision, &entry.defaults);
        let name = name.or_else(|| entry.name.clone());
        if state == CardState::Unread && name.is_some() {
            // Do nome se sabe: falta só a edição.
            state = CardState::Ask(question(Asked::Edition, Vec::new()));
        }
        let no = entry.no;
        if state == CardState::Unread && entry.state == Some(CardState::Unread) {
            return None;
        }
        if let Some(twin) = self.compare(at, name.as_deref(), &mut state) {
            // A pergunta da vizinha já é esta.
            self.entries.remove(at);
            self.queue.retain(|queued| *queued != no);
            self.repeated.insert(no, twin);
            return Some(twin);
        }
        let entry = &mut self.entries[at];
        entry.is_provisional = false;
        entry.name = name;
        if let CardState::In(entered) = &state {
            entry.copies = 1;
            entry.auto = Some(entered.clone());
        }
        entry.state = Some(state);
        self.enqueue(no);
        Some(no)
    }

    /// Compara a carta com a que passou logo antes e a que passou logo depois. A certa que pode ser
    /// uma delas vira pergunta. A devolvida é a de antes que já faz essa mesma pergunta.
    fn compare(&mut self, at: usize, name: Option<&str>, state: &mut CardState) -> Option<u64> {
        // A que nem o nome se leu pode ter sido a mão na frente, e não separa duas. A que era a
        // mesma também não.
        let is_seen =
            |entry: &&Entry| entry.name.is_some() && entry.state != Some(CardState::Out(Out::Same));
        let (before, after) = (&self.entries[..at], &self.entries[at + 1..]);
        let before = before.iter().rev().find(is_seen);
        let after = after.iter().find(is_seen);
        let is_repeat = |other: &Entry, new: &Entered| {
            let question = other.question();
            let old = question.filter(|old| matches!(old.asked, Asked::Again { .. }));
            // A resposta dela vale para as duas: têm de entrar iguais.
            let old = old.and_then(|old| other.choices(old).into_iter().next());
            old.is_some_and(|old| is_equal(&old, new))
        };
        // O banco já pode ter esta como pergunta, e ela voltaria de lá: segue por si.
        let entry = &self.entries[at];
        let is_stored = entry.stored.is_some() || entry.lost.is_some() || entry.is_writing();
        match state {
            CardState::In(new) => {
                if let Some(other) = before.filter(|other| !is_stored && is_repeat(other, new)) {
                    let twin = other.no;
                    if let Some(CardState::Ask(old)) = self
                        .get_mut(twin)
                        .map(|one| &mut one.state)
                        .and_then(Option::as_mut)
                        && let Asked::Again { times } = &mut old.asked
                    {
                        *times += 1;
                    }
                    return Some(twin);
                }
                // De uma vizinha com o mesmo nome e sem edição certa não se sabe se é outra. A de
                // depois que já pergunta por esta é que é a repetida.
                let is_twin = |other: &Entry| match &other.state {
                    Some(CardState::In(old)) => is_like(old, new),
                    Some(CardState::Ask(_)) | None => other.name.as_deref() == name,
                    Some(_) => false,
                };
                let after = after.filter(|other| !is_repeat(other, new));
                if before.is_some_and(is_twin) || after.is_some_and(is_twin) {
                    *state = again(new);
                }
            }
            CardState::Ask(new) => {
                let is_twin = |other: &Entry| other.name.as_deref() == name;
                let is_in = |other: &&Entry| other.entered().is_some();
                new.maybe_same = name.is_some()
                    && (before.is_some_and(is_twin) || after.filter(is_in).is_some_and(is_twin));
            }
            _ => {}
        }
        None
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

    /// A pessoa escolheu a edição: responde à pergunta, ou corrige a que já entrou, com as mesmas
    /// cópias. `is_finish_said`: foi o acabamento que ela disse, e não só a edição.
    pub(super) fn pick(&mut self, no: u64, entered: Entered, is_finish_said: bool) {
        let Some(entry) = self.get_mut(no) else {
            return;
        };
        entry.is_provisional = false;
        entry.name = Some(entered.print.name.clone());
        let is_open = entry.question().is_some_and(|question| {
            !is_finish_said && !is_sure(&entered.print, &entry.defaults, question.maybe_foil)
        });
        if is_open {
            // Falta a outra metade: a estrela lida não se cala.
            let mut finish = question(Asked::Finish, vec![entered.print]);
            finish.lang = entered.lang;
            finish.maybe_foil = entry.question().is_some_and(|old| old.maybe_foil);
            entry.state = Some(CardState::Ask(finish));
            return;
        }
        if entry.entered().is_none() {
            entry.copies = 1;
        }
        entry.state = Some(CardState::In(Box::new(entered)));
        self.enqueue(no);
    }

    /// Quantas das vezes em que a vizinha foi vista de novo eram outra cópia.
    pub(super) fn count_again(&mut self, no: u64, copies: u32) {
        let Some(entry) = self.get_mut(no) else {
            return;
        };
        let entered = entry.question().and_then(|question| {
            let is_again = matches!(question.asked, Asked::Again { .. });
            is_again.then(|| entry.choices(question).into_iter().next())?
        });
        let Some(entered) = entered else {
            return;
        };
        entry.copies = copies;
        entry.state = Some(if copies == 0 {
            CardState::Out(Out::Same)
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
        entry.was_outdated = false;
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
                    entry.was_outdated = true;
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

fn question(asked: Asked, prints: Vec<Print>) -> Question {
    Question {
        asked,
        prints,
        lang: None,
        maybe_foil: false,
        maybe_same: false,
    }
}

fn is_same_print(one: &Print, other: &Print) -> bool {
    (&one.set, &one.number) == (&other.set, &other.number)
}

fn is_like(one: &Entered, other: &Entered) -> bool {
    is_same_print(&one.print, &other.print)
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
    is_like(one, other) && lang(one) == lang(other) && kept(one) == kept(other)
}

fn again(entered: &Entered) -> CardState {
    let mut question = question(Asked::Again { times: 1 }, vec![entered.print.clone()]);
    question.lang.clone_from(&entered.lang);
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

/// Dá para gravar o acabamento sem perguntar? Com a estrela lida, a comum não é certa.
fn is_sure(print: &Print, defaults: &Defaults, maybe_foil: bool) -> bool {
    let finishes = finishes(print);
    let is_wanted = defaults.finish.is_some_and(|wanted| {
        finishes.contains(&wanted) && !(maybe_foil && wanted == CardFinish::Nonfoil)
    });
    finishes.len() == 1 || is_wanted
}

/// Os outros acabamentos em que esta mesma impressão saiu.
pub(super) fn other_finishes(entered: &Entered) -> Vec<Entered> {
    let others = finishes(&entered.print).into_iter();
    let others = others.filter(|finish| *finish != entered.finish);
    let others = others.map(|finish| Entered {
        finish,
        ..entered.clone()
    });
    others.collect()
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
        .map(|print| entered(print, likely(print, defaults)))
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
        // Só do modo do nome, que esta tela não pede.
        Outcome::EnterCard(card) => (Some(card.name), ask(Asked::Edition, Vec::new())),
        Outcome::AskCard { .. } | Outcome::NoAnswer => (None, CardState::Unread),
    }
}

#[cfg(test)]
mod tests;
