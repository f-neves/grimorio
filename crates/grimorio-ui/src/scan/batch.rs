//! A leva: as cartas que passaram pela câmera, na ordem, o que houve com cada uma e a fila do que
//! se pergunta. Nada aqui toca na página.

pub(super) mod bank;
mod doubt;

use std::mem;

use grimorio_core::{
    batch::{
        AskWhat, Batch as BankBatch, BatchAsk, BatchCard, BatchId, BatchReading, BatchSame, Kept,
        LineSeen,
    },
    collection::CollectionCard,
    csv::{CardCondition, CardFinish},
    scan::{Decision, Outcome, Print, ProxyClue, ProxyMark, ProxySign, Why},
    storage::StoreError,
};

use self::bank::Sending;
use super::{
    Card, CardState, Defaults, Entered, KeptBatch, KeptCard, Out, Question, ReadMarks, SignalKind,
    card::{front_name, is_mark_of, printed_name},
    images::{ImageAsk, ImageMark},
};
use crate::{collection_list::counted, failure::is_unsure, parts::MAX_QUANTITY};

pub(super) const ENGLISH: &str = "en";
pub(super) const PORTUGUESE: &str = "pt";

/// Por que o banco não tirou as cópias.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Block {
    /// A linha da coleção foi mexida por fora, e está assim.
    Touched(Box<CollectionCard>),
    /// A linha já não existe.
    Gone,
    /// O local da carta foi excluído.
    PlaceLost,
}

impl Block {
    /// O que a pergunta mostrou da linha, se é dela que se pergunta.
    pub(super) fn seen(&self) -> Option<LineSeen> {
        match self {
            Self::Touched(line) => Some(LineSeen::Here { line: line.clone() }),
            Self::Gone => Some(LineSeen::Gone),
            Self::PlaceLost => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Entry {
    pub(super) no: u32,
    /// Os da leva quando ela passou.
    defaults: Defaults,
    /// Quantas vezes ela mudou no banco, pelo que a tela viu. `None` na que nunca foi para lá.
    seen: Option<u32>,
    pub(super) name: Option<String>,
    /// O nome só desta impressão, se foi ele que se leu. Só para mostrar antes de se saber a edição.
    title: Option<String>,
    /// `None` enquanto se espera a resposta do leitor.
    pub(super) state: Option<CardState>,
    read: ReadMarks,
    /// A pessoa já mexeu na marca de proxy, ainda que a tenha deixado como estava.
    is_proxy_chosen: bool,
    /// O leitor decidiu sozinho, e a pessoa não respondeu nada.
    is_auto: bool,
    /// Quantas cópias a pessoa quer.
    pub(super) copies: u32,
    stage: Stage,
    /// O que o banco tem dela.
    stored: Option<Card>,
    /// Como a linha da coleção estava, se o banco o guarda: só na que perdeu as cópias.
    was: Option<Entered>,
    /// O que foi num pedido sem resposta: pode estar no banco, ou não.
    lost: Option<Card>,
    writing: Option<Card>,
    pub(super) error: Option<StoreError>,
    pub(super) block: Option<Block>,
    /// O "sim" da pessoa, com a linha que ela viu.
    take_anyway: Option<LineSeen>,
    /// As leituras de que a pessoa disse que ela é outra cópia.
    against: Vec<u32>,
    same_as: Option<BatchSame>,
    /// As que ela pode ser outra vez, sem a pessoa ter dito. É conta de [`doubt::doubts`].
    doubt: Vec<u32>,
    /// O que o banco achou no lugar do que se esperava.
    found: Option<Found>,
    image: ImageMark,
}

impl Entry {
    fn new(no: u32, defaults: Defaults) -> Self {
        Self {
            no,
            defaults,
            seen: None,
            name: None,
            title: None,
            state: None,
            read: ReadMarks::default(),
            is_proxy_chosen: false,
            is_auto: false,
            copies: 0,
            stage: Stage::Read,
            stored: None,
            was: None,
            lost: None,
            writing: None,
            error: None,
            block: None,
            take_anyway: None,
            against: Vec::new(),
            same_as: None,
            doubt: Vec::new(),
            found: None,
            image: ImageMark::default(),
        }
    }

    fn kept(kept: KeptCard, has_line: bool) -> Self {
        let mut entry = Self::new(kept.no, kept.card.defaults.clone());
        entry.take(kept);
        entry.found = (!has_line).then_some(Found::NoLine);
        entry
    }

    /// O banco tinha outra coisa, e é ela que está na tela?
    pub(super) fn was_outdated(&self) -> bool {
        self.found == Some(Found::Other)
    }

    /// Fica como o banco a tem.
    fn take(&mut self, kept: KeptCard) {
        self.found = None;
        self.seen = Some(kept.rev);
        self.was = kept.was;
        self.stored = Some(kept.card.clone());
        self.show(kept.card);
    }

    /// O banco ficou com este pedido. A carta que se desfez, e a que voltou, são como a linha estava, e
    /// o que a pessoa mudou depois do pedido continua valendo. Diz o que se pediu e o que a linha era.
    fn keep(
        &mut self,
        mut sent: Card,
        card: &BatchCard,
        prints: &[Print],
    ) -> Option<(Entered, Entered)> {
        self.seen = Some(card.rev);
        let mut returned = None;
        if let Some(now) = bank::returned(&sent, card, prints)
            && let Some(own) = sent.state.entered_mut()
        {
            let before = mem::replace(own, now.clone());
            // Marcar, ou tirar a marca, na coleção também é a pessoa que diz.
            self.is_proxy_chosen |= before.proxy != now.proxy;
            if let Some(own) = self.state.as_mut().and_then(CardState::entered_mut) {
                own.follow(&before, &now);
            }
            returned = Some((before, now));
        }
        self.was = sent.entered().filter(|_| card.was.is_some()).cloned();
        self.stored = Some(sent);
        returned
    }

    fn show(&mut self, card: Card) {
        self.name = card.name;
        self.state = Some(card.state);
        self.read = card.read;
        self.is_proxy_chosen = card.is_proxy_chosen;
        self.copies = card.copies;
        self.against = card.against;
        self.same_as = card.same_as;
        self.defaults = card.defaults;
    }

    /// O que se quer no banco. Enquanto se espera o leitor, nada.
    fn wanted(&self) -> Option<Card> {
        Some(Card {
            name: self.name.clone(),
            state: self.state.clone()?,
            read: self.read.clone(),
            is_proxy_chosen: self.is_proxy_chosen,
            copies: self.copies,
            against: self.against.clone(),
            same_as: self.same_as.clone(),
            defaults: self.defaults.clone(),
        })
    }

    pub(super) fn entered(&self) -> Option<&Entered> {
        match &self.state {
            Some(CardState::In(entered)) => Some(entered),
            _ => None,
        }
    }

    /// A impressão dela, se já não há outra possível. Entre várias, nenhuma: a imagem de uma delas
    /// passaria por palpite. Sem o nome lido, também.
    pub(super) fn only_print(&self) -> Option<&Print> {
        if let Some(entered) = self.state.as_ref().and_then(CardState::entered) {
            return Some(&entered.print);
        }
        if self.is_name_unread() {
            return None;
        }
        let (first, others) = self.question()?.prints.split_first()?;
        others.iter().all(|one| one == first).then_some(first)
    }

    /// A carta, se já se sabe qual é, tenha entrado ou não.
    fn card(&self) -> Option<&Entered> {
        match &self.state {
            Some(CardState::In(entered) | CardState::Twin(entered)) => Some(entered),
            _ => None,
        }
    }

    /// O que a pessoa vê dela. O toque só vale se isto não mudou.
    pub(super) fn mark(&self) -> Mark {
        Mark {
            name: self.name.clone(),
            state: self.state.clone(),
            copies: self.copies,
            doubt: self.doubt.clone(),
        }
    }

    pub(super) fn question(&self) -> Option<&Question> {
        match &self.state {
            Some(CardState::Ask(question)) => Some(question),
            _ => None,
        }
    }

    /// Ela está marcada como proxy? Na pergunta, a marca é a que vai com qualquer das respostas.
    pub(super) fn is_proxy(&self) -> bool {
        match self.question() {
            Some(question) if !question.prints.is_empty() => {
                question.prints.iter().all(|print| self.proxy_if(print))
            }
            _ => self.is_marked(),
        }
    }

    fn is_marked(&self) -> bool {
        self.card()
            .map_or(self.defaults.proxy, |entered| entered.proxy)
    }

    /// A marca dela, se for esta impressão. A que a pessoa pôs, e a da leva, vão junto; a do leitor é
    /// da impressão que a causou, e de uma cópia só.
    pub(super) fn proxy_if(&self, print: &Print) -> bool {
        if self.is_proxy_chosen || self.defaults.proxy {
            return self.is_marked();
        }
        let is_certain = |print| self.read.proxy_sign(print) == Some(ProxySign::Certain);
        match self.card() {
            Some(own) if is_same_print(&own.print, print) => own.proxy,
            Some(own) => {
                own.proxy && !is_certain(&own.print) || self.copies <= 1 && is_certain(print)
            }
            None => is_certain(print),
        }
    }

    /// O nome impresso nela, se não é o de sempre. Sem saber a edição, o que todas as opções da pergunta
    /// trazem ou, se não é um só, o que se leu.
    pub(super) fn printed(&self) -> Option<&str> {
        if let Some(own) = self.state.as_ref().and_then(CardState::entered) {
            return printed_name(&own.print);
        }
        let shared = || {
            let mut names = self.question()?.prints.iter().map(printed_name);
            let first = names.next()??;
            names.all(|name| name == Some(first)).then_some(first)
        };
        shared().or(self.title.as_deref())
    }

    /// Leu-se só o rodapé: a carta que ele diz pode ser outra.
    pub(super) fn is_name_unread(&self) -> bool {
        self.read.told.why == format!("{:?}", Why::NameNotRead)
    }

    /// O que o leitor viu nela de proxy. Nada, se a marca é da pessoa ou da leva.
    pub(super) fn proxy_note(&self) -> Option<String> {
        if self.entered().is_some() && !self.has_copy() {
            return None;
        }
        match (self.card(), self.question()) {
            (Some(own), _) => self.proxy_note_if(&own.print),
            (None, Some(question)) => match &question.prints[..] {
                [print] => self.proxy_note_if(print),
                // Cada opção diz o seu.
                _ => None,
            },
            (None, None) => None,
        }
    }

    /// O mesmo, se ela for esta impressão.
    pub(super) fn proxy_note_if(&self, print: &Print) -> Option<String> {
        if self.is_proxy_chosen || self.defaults.proxy {
            return None;
        }
        let is_marked = self.proxy_if(print);
        let marks = self.read.told.proxies().into_iter();
        let marks = marks.filter(|mark| is_mark_of(mark, print));
        let marks = marks.filter(|mark| !is_marked || mark.sign == ProxySign::Certain);
        let mut clues: Vec<_> = marks.map(|mark| clue_name(mark.clue)).collect();
        clues.dedup();
        let what = if is_marked { "Proxy" } else { "Pode ser proxy" };
        (!clues.is_empty()).then(|| format!("{what}: {}.", clues.join(" e ")))
    }

    /// Nada dela espera a pessoa nem ficou em dúvida no banco: o leitor pode marcá-la. Senão, a marca
    /// iria de carona num pedido que a pessoa fez, ou autorizou, sem saber dela.
    fn is_quiet(&self) -> bool {
        self.error.is_none()
            && self.block.is_none()
            && self.lost.is_none()
            && self.take_anyway.is_none()
    }

    /// O banco não mexeu na linha da coleção. Se a marca de proxy era só do leitor, ela volta atrás
    /// sem perguntar, e fica a sugestão. O resto do pedido continua valendo. Diz se voltou.
    fn take_back_mark(&mut self) -> bool {
        let Some(CardState::In(old)) = self.stored.as_ref().map(|card| &card.state) else {
            return false;
        };
        let Some(CardState::In(entered)) = &mut self.state else {
            return false;
        };
        let is_of_reader = !self.is_proxy_chosen && !self.defaults.proxy;
        let is_new = entered.proxy && !old.proxy && is_same_print(&entered.print, &old.print);
        if is_of_reader && is_new {
            entered.proxy = false;
        }
        is_of_reader && is_new
    }

    /// Junta um sinal de proxy que veio depois da resposta. Ele desmente a foil, e quem a tira é
    /// [`Self::drop_foil`]: até lá, ela e o sinal ficam juntos no que se leu.
    fn see_proxy(&mut self, mark: ProxyMark) {
        let was_foil = self.read.told.is_foil;
        self.read.told.add_proxy(mark);
        self.read.told.is_foil = was_foil;
    }

    /// O leitor a deu como foil, e depois viu nela um sinal de proxy: a cópia impressa traz a estrela
    /// da original. Ela volta ao que seria sem a estrela, e quase sempre é pergunta. O resto que a
    /// pessoa mudou continua. Diz se mudou.
    fn drop_foil(&mut self) -> bool {
        let told = &self.read.told;
        if !told.is_foil || told.proxies().is_empty() || !self.is_quiet() {
            return false;
        }
        let entered = match &self.state {
            // A cancelada não volta a perguntar. Se voltar à leva, sim.
            Some(CardState::In(entered)) if self.copies > 0 => entered,
            Some(CardState::Twin(entered)) => entered,
            _ => return false,
        };
        let mut entered = (**entered).clone();
        self.read.told.is_foil = false;
        if is_sure(&entered.print, &self.defaults, self.read.told.maybe_foil) {
            entered.finish = likely(&entered.print, &self.defaults);
            if let Some(own) = self.state.as_mut().and_then(CardState::entered_mut) {
                *own = entered;
            }
            return true;
        }
        self.defaults.condition = entered.condition;
        self.defaults.location = entered.location;
        if self.is_proxy_chosen {
            self.defaults.proxy = entered.proxy;
        }
        self.is_auto = false;
        self.state = Some(CardState::Ask(Question {
            lang: entered.lang,
            ..question(AskWhat::Finish, vec![entered.print])
        }));
        true
    }

    /// Pode ser também uma que não está entre as opções.
    pub(super) fn has_more(&self) -> bool {
        self.read.has_more()
    }

    /// A primeira destas opções é a que o leitor deu como a mais provável? Só aqui se decide se há
    /// palpite. Sem o nome lido, ou se ela não tem nenhum dos idiomas que a carta pode ter, pode não
    /// ser nenhuma delas.
    pub(super) fn is_first_likely(&self, choices: &[Entered]) -> bool {
        let told = &self.read.told;
        let likely = told.options.first().filter(|_| told.is_first_likely);
        let shown = choices.first().map(|one| &one.print);
        likely.zip(shown).is_some_and(|((set, number), print)| {
            let mut langs = told.lang.iter().chain(&told.maybe_langs);
            (set, number) == (&print.set, &print.number)
                && langs.any(|lang| lang_id(print, lang).is_some())
        }) && self.name.is_some()
            && !self.is_name_unread()
    }

    /// O que se leu na carta diz um idioma que esta impressão não tem?
    fn is_other_lang(&self, print: &Print) -> bool {
        is_other_lang(&self.read, print)
    }

    /// O leitor deixou mais de um idioma em aberto?
    pub(super) fn has_open_langs(&self) -> bool {
        !self.read.told.maybe_langs.is_empty()
    }

    /// E o leitor não soube dizer qual?
    pub(super) fn is_unnamed_lang(&self, print: &Print) -> bool {
        self.read.told.lang.is_none() && self.is_other_lang(print)
    }

    /// O idioma que a pessoa disse, o lido ou o da leva. `None` se ninguém sabe.
    pub(super) fn likely_lang(&self) -> Option<String> {
        let read = likely_lang(&self.read, &self.defaults);
        self.told_lang(read.as_deref()).or(read)
    }

    /// O idioma que a pessoa disse: o da carta, se ele não é o que se leu e ela existe no que se leu.
    fn told_lang(&self, read: Option<&str>) -> Option<String> {
        let (print, lang) = match self.own_state()? {
            CardState::In(entered) | CardState::Twin(entered) => (&entered.print, &entered.lang),
            CardState::Ask(question) if question.asked == AskWhat::Proxy => {
                (question.prints.first()?, &question.lang)
            }
            _ => return None,
        };
        let lang = lang.as_ref().filter(|lang| !lang.is_empty())?;
        let is_told = match read {
            Some(read) => lang != read && lang_id(print, read).is_some(),
            None => open_langs(&self.read, print).len() > 1,
        };
        is_told.then(|| lang.clone())
    }

    /// Os idiomas entre os quais falta decidir, se ela for esta impressão. Vazio se já se sabe.
    pub(super) fn open_langs(&self, print: &Print) -> Vec<String> {
        if self.likely_lang().is_some() {
            return Vec::new();
        }
        let langs = open_langs(&self.read, print);
        if langs.len() > 1 { langs } else { Vec::new() }
    }

    /// Falta a edição, e às vezes até o nome.
    fn ask_edition(&self) -> Question {
        Question {
            lang: self.likely_lang(),
            ..question(AskWhat::Edition, Vec::new())
        }
    }

    /// O que cada opção da pergunta dela grava.
    pub(super) fn choices(&self, question: &Question) -> Vec<Entered> {
        let mut defaults = self.defaults.clone();
        // Corrigir não muda o que não se pediu.
        if let Some(old) = self.entered() {
            defaults.location.clone_from(&old.location);
            defaults.condition = old.condition;
        }
        let mut choices = choices(question, &defaults);
        if question.lang.is_none() {
            // Na pergunta do idioma, e ao corrigir, cada um é uma opção. Nas outras, ele se pergunta
            // depois.
            let is_split = question.asked == AskWhat::Lang || self.card().is_some();
            let each = choices.into_iter().flat_map(|entered| {
                let mut langs = open_langs(&self.read, &entered.print);
                if is_split || langs.len() == 1 {
                    langs.retain(|lang| lang_id(&entered.print, lang).is_some());
                } else {
                    langs.clear();
                }
                if langs.is_empty() {
                    return vec![entered];
                }
                let langs = langs.into_iter().map(|lang| Entered {
                    lang: Some(lang),
                    ..entered.clone()
                });
                langs.collect()
            });
            choices = each.collect();
        }
        for entered in &mut choices {
            entered.proxy = self.proxy_if(&entered.print);
        }
        choices
    }

    /// Já se sabe tudo dela, menos talvez se é proxy: entra, ou pergunta.
    fn enter(&mut self, entered: Entered) -> CardState {
        let is_doubt =
            !entered.proxy && !self.is_proxy_chosen && self.read.has_proxy_doubt(&entered.print);
        if is_doubt {
            return CardState::Ask(proxy_question(entered));
        }
        // A que entrou e voltou a ser pergunta guarda as cópias que a pessoa disse.
        self.copies = self.copies.max(1);
        CardState::In(Box::new(entered))
    }

    pub(super) fn is_settled(&self) -> bool {
        // Com um pedido a caminho, o que o banco tem ainda vai mudar.
        self.writing.is_none() && self.lost.is_none() && self.stored == self.wanted()
    }

    pub(super) fn is_writing(&self) -> bool {
        self.writing.is_some()
    }

    /// O que falta a pessoa dizer dela.
    pub(super) fn missing(&self) -> Option<Doubt> {
        if self.block.is_some() {
            return Some(Doubt::Line);
        }
        match &self.state {
            Some(CardState::Ask(question)) => Some(match question.asked {
                AskWhat::Lang => Doubt::Lang,
                AskWhat::Finish => Doubt::Finish,
                AskWhat::Proxy => Doubt::Proxy,
                AskWhat::Edition | AskWhat::Token => Doubt::Edition,
            }),
            Some(CardState::Unread) => Some(Doubt::Unread),
            _ => self.asks_copies().then_some(Doubt::Copies),
        }
    }

    pub(super) fn asks(&self) -> bool {
        self.block.is_some() || self.question().is_some() || self.asks_copies()
    }

    /// Como ela está ou, se é a mesma de outra, como estava.
    fn own_state(&self) -> Option<&CardState> {
        match &self.state {
            Some(CardState::Same(before)) => Some(before),
            state => state.as_ref(),
        }
    }

    /// Que carta ela é, pelo que se sabe agora.
    fn identity(&self) -> BatchSame {
        let print = match self.own_state() {
            Some(CardState::In(entered) | CardState::Twin(entered)) => Some(&entered.print),
            // Falta só o acabamento, o idioma ou se é proxy.
            Some(CardState::Ask(Question {
                asked: AskWhat::Finish | AskWhat::Lang | AskWhat::Proxy,
                prints,
                ..
            })) if prints.len() == 1 => prints.first(),
            _ => None,
        };
        BatchSame {
            no: self.no,
            name: self.name.clone(),
            print: print.map(|print| (print.set.clone(), print.number.clone())),
        }
    }

    /// As impressões que ela é, ou pode ser: as lidas e a escolhida.
    fn prints(&self) -> impl Iterator<Item = &Print> {
        let now = match self.own_state() {
            Some(CardState::In(entered) | CardState::Twin(entered)) => {
                std::slice::from_ref(&entered.print)
            }
            Some(CardState::Ask(question)) => &question.prints,
            _ => &[],
        };
        self.read.prints.iter().chain(now)
    }

    /// As duas podem ser a mesma carta? Pelo nome, se de uma delas não se sabem todas as impressões.
    fn is_twin(&self, other: &Self) -> bool {
        let is_vague = |entry: &Self| entry.read.has_more() || entry.prints().next().is_none();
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
        let stored = self.stored.as_ref().filter(|_| self.stored_copies() > 0);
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
            None | Some(CardState::Ask(_) | CardState::Twin(_) | CardState::Unread) => true,
            Some(CardState::In(_)) => self.copies > 0 && self.stored != self.wanted(),
            Some(CardState::Same(_) | CardState::Out(_)) => false,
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

    /// O aviso que ela pede, sem a pessoa ter mexido: entrou, e o banco a tem, ou espera alguém.
    pub(super) fn sign(&self) -> Option<SignalKind> {
        if self.needs_care() {
            return Some(SignalKind::ToCheck);
        }
        let is_in = self.is_auto && self.is_inside() && self.copies > 0;
        (is_in && self.is_settled()).then_some(SignalKind::Entered)
    }

    /// O banco disse que a linha dela já não existe?
    pub(super) fn has_no_line(&self) -> bool {
        self.found == Some(Found::NoLine)
    }

    /// O banco a esperava, e já não a tem na leva?
    pub(super) fn is_missing(&self) -> bool {
        self.found == Some(Found::Missing)
    }

    /// Quantas cópias dela estão gravadas.
    fn stored_copies(&self) -> u32 {
        let stored = self.stored.as_ref().filter(|_| !self.has_no_line());
        stored.map_or(0, |card| card.copies)
    }

    /// Ela tem, ou vai ter, uma cópia na coleção?
    pub(super) fn has_copy(&self) -> bool {
        self.entered().is_some() && self.copies > 0 && !self.has_no_line()
    }

    /// Já se pediu ao banco que ela entrasse?
    fn is_inside(&self) -> bool {
        let sent = [&self.lost, &self.writing].into_iter().flatten();
        self.stored_copies() > 0 || sent.into_iter().any(|card| card.copies > 0)
    }

    /// Outra pode ser a mesma que ela: tem cópia, ou ainda pode vir a ter.
    fn is_kept(&self) -> bool {
        let is_open = matches!(
            self.state,
            None | Some(CardState::Ask(_) | CardState::Twin(_))
        );
        is_open || self.has_copy()
    }

    /// Já se sabe que carta ela é? A que não se leu, e a que ainda pode mudar, não separam duas.
    fn is_certain(&self) -> bool {
        self.state.is_some() && self.stage != Stage::Waiting && self.name.is_some()
    }

    /// Pergunta-se quantas cópias são?
    fn asks_copies(&self) -> bool {
        let is_open = self.block.is_none();
        match self.state {
            Some(CardState::Twin(_)) => is_open,
            Some(CardState::In(_)) => is_open && !self.doubt.is_empty(),
            _ => false,
        }
    }

    /// O que houve com a gravação que falhou, sem o motivo.
    pub(super) fn trouble(&self) -> String {
        if self.entered().is_none() && self.stored_copies() == 0 {
            return "Isto ainda não ficou guardado.".to_owned();
        }
        let is_same = |card: &Card| self.state.as_ref() == Some(&card.state);
        match (&self.stored, self.copies) {
            _ if self.lost.is_some() && self.copies == 0 => {
                "Não sei se saiu da coleção.".to_owned()
            }
            _ if self.lost.is_some() => "Não sei se foi gravada.".to_owned(),
            (Some(card), 0) if card.copies > 0 => "Não saiu da coleção.".to_owned(),
            (Some(card), _) if card.copies > 0 && !is_same(card) => {
                "A correção não foi gravada.".to_owned()
            }
            (Some(card), copies) if card.copies == copies => {
                "Isto ainda não ficou guardado.".to_owned()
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

/// Quem ainda pode mudar o que se sabe da carta.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// Só se perguntou porque a carta saiu antes da resposta, que ainda pode chegar.
    Waiting,
    /// O leitor respondeu, e pode responder melhor.
    Read,
    /// A pessoa respondeu: o que o leitor disser já não vale.
    Told,
}

/// O que falta a pessoa dizer de uma carta, na ordem em que se confere.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Doubt {
    Lang,
    Finish,
    Proxy,
    Edition,
    Copies,
    /// A linha da coleção que se mexeu por fora, ou o local que sumiu.
    Line,
    Unread,
}

impl Doubt {
    /// O que se diz da carta.
    pub(super) fn text(self) -> &'static str {
        match self {
            Self::Lang => "falta o idioma",
            Self::Finish => "comum ou foil?",
            Self::Proxy => "proxy ou original?",
            Self::Edition => "falta a edição",
            Self::Copies => "outra cópia ou a mesma?",
            Self::Line => "a coleção mudou",
            Self::Unread => "não li o nome",
        }
    }
}

/// O que se responde de várias cartas de uma vez. Só o que não depende de qual carta é.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Answer {
    Lang(String),
    Finish(CardFinish),
    /// Cada leitura é uma cópia.
    Copies,
}

/// Uma carta antes de a pessoa mexer nela. Sem a carta, ainda se esperava o leitor.
#[derive(Clone, Debug, PartialEq)]
struct Before {
    no: u32,
    card: Option<Card>,
    title: Option<String>,
    stage: Stage,
    is_auto: bool,
    /// Como ela ficou: se mudou depois disso, já não se desfaz.
    after: Option<(Option<CardState>, u32)>,
}

impl Before {
    /// A linha era outra coisa: o "Desfazer" volta a ela, e não ao que se pensava.
    fn follow(&mut self, sent: &Entered, line: &Entered) {
        let after = self.after.as_mut().and_then(|(state, _)| state.as_mut());
        if let Some(own) = after.and_then(CardState::entered_mut) {
            own.follow(sent, line);
        }
        if let Some(card) = &mut self.card {
            card.is_proxy_chosen |= sent.proxy != line.proxy;
            if let Some(own) = card.state.entered_mut() {
                own.follow(sent, line);
            }
        }
    }
}

/// O que o banco tinha no lugar do que se esperava.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Found {
    /// Outra coisa, que é a que está na tela.
    Other,
    /// Nada: a linha dela já não existe.
    NoLine,
    /// Nem a carta: ela não está mais guardada na leva.
    Missing,
}

/// Como a carta estava quando a pessoa a viu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Mark {
    name: Option<String>,
    state: Option<CardState>,
    copies: u32,
    doubt: Vec<u32>,
}

/// Uma leitura de uma pergunta, com as cópias que tem e as outras que ela pode ser: é do que a
/// pessoa fala ao responder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SeenCard {
    pub(super) no: u32,
    pub(super) copies: u32,
    doubt: Vec<BatchSame>,
}

pub(super) type Seen = Vec<SeenCard>;

/// A pergunta de quantas cópias são: as leituras seguidas da mesma carta, juntas só na tela.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Copies {
    pub(super) seen: Seen,
    pub(super) entered: Entered,
    /// Há outra na leva de que elas podem ser a volta?
    pub(super) is_repeated: bool,
    /// Alguma já está na coleção?
    pub(super) is_inside: bool,
}

impl Copies {
    /// Quantas cópias saem da coleção, se tantas destas leituras são outra cópia.
    pub(super) fn taken(&self, copies: u32) -> u32 {
        let rest = self.seen.iter().zip(0..).filter(|(_, at)| *at >= copies);
        rest.map(|(one, _)| one.copies).sum()
    }
}

/// Os padrões novos, enquanto não se sabe se o banco os tem.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Saving {
    Waiting,
    /// A resposta não veio: falta reler a leva.
    Unsure,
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
    /// O banco não consegue lê-la, e só a pessoa a fecha. Com o erro de quem já tentou.
    Unreadable(Option<StoreError>),
    /// A pessoa mandou fechar a que não se lê.
    Closing,
}

/// Por que a tela parou.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stuck {
    /// Não se sabe se a leva terminou.
    Unsure,
    Over,
    Unreadable,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Batch {
    /// Quantas terminaram antes desta. A tela aberta reabre a câmera quando isto muda, tenha ou não
    /// sido ela que pediu o fim.
    turn: u32,
    /// Vazio enquanto o banco não a entregou.
    id: BatchId,
    defaults: Defaults,
    /// Falta dizer para onde vão as próximas.
    is_place_lost: bool,
    /// O número da última carta de quando o leitor abriu: a conta dele recomeça.
    base: u32,
    /// O número desta abertura da câmera, que o leitor diz.
    opening: Option<u64>,
    /// Em ordem de número.
    entries: Vec<Entry>,
    /// O fim que se pediu ao banco.
    end: Option<End>,
    /// Os padrões novos esperam o banco. Até se saber deles, valem os de antes, e nada se lê.
    saving: Option<Saving>,
    /// O último gesto da pessoa, para o "Desfazer". Vazio se não há.
    last: Vec<Before>,
    /// Quantos gestos mudaram alguma carta.
    gestures: u32,
    /// No gesto que mandou ler de novo, a última carta que havia.
    until: Option<u32>,
    /// As que ela mandou ler de novo: a leitura nova não é uma volta delas.
    refused: Vec<u32>,
    /// A pergunta aberta na tela: o que o leitor disser dela não a troca.
    held: Option<u32>,
    /// As que mudaram e ainda não se mandaram ao banco.
    touched: Vec<u32>,
    /// Algo foi à coleção, e as fichas dele ainda não se pediram.
    owes_sheets: bool,
}

impl Default for Batch {
    fn default() -> Self {
        Self {
            turn: 0,
            id: BatchId(String::new()),
            defaults: first_defaults(),
            is_place_lost: false,
            base: 0,
            opening: None,
            entries: Vec::new(),
            end: None,
            saving: None,
            last: Vec::new(),
            gestures: 0,
            until: None,
            refused: Vec::new(),
            held: None,
            touched: Vec::new(),
            owes_sheets: false,
        }
    }
}

impl Batch {
    pub(super) fn turn(&self) -> u32 {
        self.turn
    }

    pub(super) fn is_loaded(&self) -> bool {
        !self.id.0.is_empty()
    }

    pub(super) fn id(&self) -> &BatchId {
        &self.id
    }

    /// O local dela não existe mais, e é preciso dizer outro.
    pub(super) fn lose_place(&mut self) {
        self.is_place_lost = true;
    }

    /// O que o banco tinha guardado.
    pub(super) fn load(&mut self, kept: KeptBatch) {
        self.id = kept.id;
        let has_line = |card: &KeptCard| !kept.gone.contains(&card.no);
        let cards = kept.cards.into_iter();
        self.entries = cards
            .map(|card| {
                let has_line = has_line(&card);
                Entry::kept(card, has_line)
            })
            .collect();
        self.defaults = kept.defaults;
        self.is_place_lost = kept.is_place_lost;
        self.entries.sort_by_key(|entry| entry.no);
        self.forget_missing();
        self.last.clear();
        self.refused.clear();
        self.review();
        self.start_count();
    }

    /// A leitura que não chegou ao banco deixa o número para outra carta, e o que se disse dela não
    /// vale para essa.
    fn forget_missing(&mut self) {
        let nos: Vec<_> = self.entries.iter().map(|entry| entry.no).collect();
        for entry in &mut self.entries {
            let count = entry.against.len();
            entry.against.retain(|no| nos.binary_search(no).is_ok());
            if entry.against.len() != count {
                self.touched.push(entry.no);
            }
        }
    }

    /// Manda os padrões novos ao banco. Devolve de que leva. Enquanto não se sabe dos de antes, não.
    pub(super) fn begin_defaults(&mut self) -> Option<BatchId> {
        if self.saving.is_some() {
            return None;
        }
        self.saving = Some(Saving::Waiting);
        Some(self.id.clone())
    }

    pub(super) fn is_saving_defaults(&self) -> bool {
        self.saving == Some(Saving::Waiting)
    }

    /// Não se sabe que padrões o banco tem?
    pub(super) fn is_unsure_of_defaults(&self) -> bool {
        self.saving == Some(Saving::Unsure)
    }

    /// Dá para ler: os padrões são os do banco.
    pub(super) fn can_start(&self) -> bool {
        self.saving.is_none()
    }

    /// O banco disse de novo que leva está aberta, se há uma, e com que padrões.
    pub(super) fn reread(&mut self, open: Option<&BankBatch>) {
        if !self.is_unsure_of_defaults() {
            return;
        }
        self.saving = None;
        let Some(kept) = open.filter(|open| open.id == self.id) else {
            self.found_over();
            return;
        };
        if kept.is_place_lost {
            self.defaults = kept.defaults.clone();
            self.is_place_lost = true;
        } else {
            self.set_defaults(&kept.defaults);
        }
    }

    pub(super) fn defaults(&self) -> &Defaults {
        &self.defaults
    }

    pub(super) fn is_place_lost(&self) -> bool {
        self.is_place_lost
    }

    /// A leva que vem depois desta: o mesmo lugar, e a edição travada não passa.
    pub(super) fn following(&self) -> Self {
        Self {
            turn: self.turn + 1,
            owes_sheets: self.owes_sheets,
            defaults: Defaults {
                no_promos: false,
                set: None,
                // O "Comuns" de antes do automático não era escolha de ninguém.
                is_finish_auto: self.defaults.finish == Some(CardFinish::Nonfoil)
                    || self.defaults.is_finish_auto,
                finish: self
                    .defaults
                    .finish
                    .filter(|one| *one != CardFinish::Nonfoil),
                ..self.defaults.clone()
            },
            ..Self::default()
        }
    }

    /// O banco aceitou os padrões novos. Valem para as próximas e para o local das que ficaram sem
    /// ele.
    pub(super) fn set_defaults(&mut self, defaults: &Defaults) {
        self.defaults = defaults.clone();
        self.is_place_lost = false;
        let mut freed = Vec::new();
        for entry in &mut self.entries {
            if entry.block == Some(Block::PlaceLost) {
                entry.block = None;
                entry.defaults.location.clone_from(&defaults.location);
                if let Some(CardState::In(entered) | CardState::Twin(entered)) = &mut entry.state {
                    entered.location.clone_from(&defaults.location);
                }
                freed.push(entry.no);
            }
        }
        for no in freed {
            self.changed(no);
        }
    }

    /// A resposta do banco aos padrões desta leva: a de outra não toca nesta.
    pub(super) fn answered_defaults(
        &mut self,
        id: &BatchId,
        defaults: &Defaults,
        answer: &Result<(), StoreError>,
    ) {
        if self.id != *id {
            return;
        }
        self.saving = None;
        match answer {
            Ok(()) => self.set_defaults(defaults),
            Err(StoreError::Invalid(_)) => self.found_over(),
            Err(StoreError::UnreadableBatch(id)) => self.found_unreadable(id),
            Err(error) if is_unsure(error) => self.saving = Some(Saving::Unsure),
            Err(_) => {}
        }
    }

    /// O leitor vai contar do começo. A leva é a mesma.
    pub(super) fn start_count(&mut self) {
        self.base = self.entries.last().map_or(0, |entry| entry.no);
    }

    /// Ninguém mais espera resposta.
    pub(super) fn leave(&mut self) {
        let waiting = self.entries.iter().filter(|entry| entry.state.is_none());
        let waiting: Vec<u32> = waiting.map(|entry| entry.no).collect();
        for no in waiting {
            self.give_up(no);
        }
    }

    /// Fica com o que se leu da carta: o nome vira pergunta de edição.
    fn give_up(&mut self, no: u32) {
        if let Some(entry) = self.get_mut(no)
            && entry.state.is_none()
        {
            entry.stage = Stage::Waiting;
            entry.state = Some(if entry.name.is_some() {
                CardState::Ask(entry.ask_edition())
            } else {
                CardState::Unread
            });
            self.changed(no);
        }
    }

    /// Esta mudou, seja por quem for: refaz a conta da leva inteira.
    fn changed(&mut self, no: u32) {
        self.touch(no);
        self.review();
    }

    fn touch(&mut self, no: u32) {
        if !self.touched.contains(&no) {
            self.touched.push(no);
        }
    }

    /// As que mudaram, para gravar.
    pub(super) fn take_touched(&mut self) -> Vec<u32> {
        mem::take(&mut self.touched)
    }

    /// O que está em dúvida, e o que se pergunta, pelo que a leva é agora.
    fn review(&mut self) {
        // Da mais velha para a mais nova: a que volta a ser pergunta segura as que são a mesma dela.
        for at in 0..self.entries.len() {
            if !doubt::is_loose(&self.entries, at) {
                continue;
            }
            let entry = &mut self.entries[at];
            if let Some(CardState::Same(before)) = entry.state.take() {
                entry.state = Some(*before);
                entry.same_as = None;
                let no = entry.no;
                self.touch(no);
            }
        }
        for at in 0..self.entries.len() {
            if self.entries[at].drop_foil() {
                self.touch(self.entries[at].no);
            }
        }
        let doubts = doubt::doubts(&self.entries, &self.refused);
        for (at, doubt) in doubts.into_iter().enumerate() {
            let entry = &mut self.entries[at];
            entry.doubt = doubt;
            if entry.doubt.is_empty() || entry.is_inside() {
                continue;
            }
            // Ainda não entrou: só entra com a resposta.
            if let Some(CardState::In(entered)) = &entry.state {
                entry.state = Some(CardState::Twin(entered.clone()));
                entry.copies = 0;
                if entry.stored.is_none() && entry.lost.is_none() {
                    entry.is_auto = false;
                }
                let no = entry.no;
                self.touch(no);
            }
        }
    }

    pub(super) fn get(&self, no: u32) -> Option<&Entry> {
        self.entries.get(find(&self.entries, no).ok()?)
    }

    fn get_mut(&mut self, no: u32) -> Option<&mut Entry> {
        let at = find(&self.entries, no).ok()?;
        self.entries.get_mut(at)
    }

    /// A carta desta leitura, que pode ser mais velha que a da câmera.
    fn at(&mut self, reading: u32) -> usize {
        let no = self.base + reading;
        match find(&self.entries, no) {
            Ok(at) => at,
            Err(at) => {
                let mut entry = Entry::new(no, self.defaults.clone());
                entry.image = ImageMark::of(self.opening);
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

    pub(super) fn is_current(&self, reading: u32) -> bool {
        let no = self.base + reading;
        self.current().is_some_and(|entry| entry.no == no)
    }

    /// A da câmera se responde junto com esta?
    pub(super) fn is_about_current(&self, no: u32) -> bool {
        let group = self.group(no);
        self.current()
            .is_some_and(|entry| group.contains(&entry.no))
    }

    /// O que espera a pessoa, por espécie e na ordem da leva. As cópias seguidas são uma só.
    pub(super) fn waiting(&self) -> Vec<(Doubt, u32)> {
        let entries = self.entries.iter();
        let open = entries.filter_map(|entry| Some((entry.missing()?, entry.no)));
        let mut open: Vec<_> = open
            .filter(|(what, no)| *what != Doubt::Copies || self.group(*no).first() == Some(no))
            .collect();
        open.sort_unstable();
        open
    }

    /// As leituras que se respondem com esta: as da mesma carta, seguidas, de que se perguntam as
    /// cópias. As outras se respondem sozinhas.
    fn group(&self, no: u32) -> Vec<u32> {
        let Ok(at) = find(&self.entries, no) else {
            return Vec::new();
        };
        let me = &self.entries[at];
        if !me.asks_copies() {
            return vec![no];
        }
        let is_equal = |one: &Entry| one.card().zip(me.card()).is_some_and(is_equal);
        let is_like = |one: &&Entry| one.asks_copies() && is_equal(one);
        let is_there = |one: &&Entry| is_like(one) || !one.is_certain();
        let before = self.entries[..at].iter().rev().take_while(is_there);
        let after = self.entries[at + 1..].iter().take_while(is_there);
        let others = before.chain(after).filter(is_like);
        let mut nos: Vec<_> = others.map(|one| one.no).chain([no]).collect();
        nos.sort_unstable();
        nos
    }

    /// A pergunta de quantas cópias são, se é a desta.
    pub(super) fn copies_asked(&self, no: u32) -> Option<Copies> {
        let entry = self.get(no).filter(|entry| entry.asks_copies())?;
        let nos = self.group(no);
        let group = nos.iter().filter_map(|no| self.get(*no));
        Some(Copies {
            entered: entry.card()?.clone(),
            is_repeated: group.clone().any(|one| {
                let mut doubt = one.doubt.iter().filter(|other| !nos.contains(other));
                doubt.any(|other| self.get(*other).is_some_and(Entry::is_kept))
            }),
            is_inside: group.clone().any(Entry::is_inside),
            seen: self.seen(no),
        })
    }

    pub(super) fn seen(&self, no: u32) -> Seen {
        let group = self.group(no).into_iter();
        let group = group.filter_map(|no| self.get(no));
        let group = group.map(|entry| {
            let doubt = entry.doubt.iter().filter_map(|no| self.get(*no));
            SeenCard {
                no: entry.no,
                copies: entry.copies,
                doubt: doubt.map(Entry::identity).collect(),
            }
        });
        group.collect()
    }

    /// Se esta, de que ainda não se sabe a edição, pode ser uma da leva outra vez, com quem ela se
    /// compara.
    pub(super) fn repeated(&self, no: u32) -> Option<Seen> {
        self.same_as(no).map(|_| self.seen(no))
    }

    /// De qual da leva ela é a mesma, se a pessoa disser que é.
    fn same_as(&self, no: u32) -> Option<BatchSame> {
        let doubt = self.get(no)?.doubt.iter();
        let mut doubt = doubt.filter_map(|other| self.get(*other));
        doubt.find(|other| other.is_kept()).map(Entry::identity)
    }

    /// Quantas não se gravaram.
    pub(super) fn problem_count(&self) -> usize {
        let open = self.entries.iter();
        open.filter(|entry| entry.error.is_some()).count()
    }

    /// O lugar da carta na leva, e o nome da que veio antes.
    pub(super) fn place(&self, no: u32) -> Option<(usize, Option<String>)> {
        let at = self.entries.iter().position(|entry| entry.no == no)?;
        let before = self.entries[..at].last();
        let name = |entry: &'_ Entry| -> Option<String> {
            entry
                .printed()
                .map(str::to_owned)
                .or_else(|| entry.name.clone())
        };
        Some((at + 1, before.and_then(name)))
    }

    /// As outras que a tela mostra debaixo desta, da mais nova para a mais velha: as que falharam,
    /// as que se gravam e as duas últimas que se resolveram. As perguntas esperam na fila.
    pub(super) fn others(&self, shown: Option<u32>) -> Vec<u32> {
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

    /// Uma carta foi à coleção, que pode não ter a ficha dela.
    pub(super) fn owe_sheets(&mut self) {
        self.owes_sheets = true;
    }

    /// É hora de pedir as fichas? Uma vez, e só depois da última gravação.
    pub(super) fn take_sheets(&mut self) -> bool {
        !self.is_writing() && mem::take(&mut self.owes_sheets)
    }

    /// Nada pede a pessoa nem espera o banco: a leva pode terminar.
    pub(super) fn can_finish(&self) -> bool {
        let is_done =
            |entry: &Entry| entry.state.is_some() && entry.is_settled() && !entry.needs_care();
        !self.entries.is_empty() && self.entries.iter().all(is_done)
    }

    /// Daqui até a resposta, nada muda nela.
    pub(super) fn begin_end(&mut self) -> Option<BatchId> {
        self.end = Some(match self.end {
            Some(End::Unsure) => End::Asking,
            Some(End::Unreadable(_)) => End::Closing,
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

    /// Uma resposta atrasada pode dizer depois que ela já terminou.
    pub(super) fn stuck(&self) -> Option<Stuck> {
        match self.end.as_ref()? {
            End::Unsure | End::Asking => Some(Stuck::Unsure),
            End::Over => Some(Stuck::Over),
            End::Unreadable(_) | End::Closing => Some(Stuck::Unreadable),
            End::Waiting | End::Failed(_) => None,
        }
    }

    /// A tela parou, e espera o banco responder de novo?
    pub(super) fn is_asking_end(&self) -> bool {
        matches!(self.end, Some(End::Asking | End::Closing))
    }

    pub(super) fn is_over(&self) -> bool {
        self.end == Some(End::Over)
    }

    /// O banco disse que ela já terminou.
    pub(super) fn found_over(&mut self) {
        self.end = Some(End::Over);
    }

    /// O banco disse que não consegue ler a leva aberta. Nada a fecha sem a pessoa mandar.
    pub(super) fn found_unreadable(&mut self, id: &BatchId) {
        if self.is_ending() || self.is_loaded() && self.id != *id {
            return;
        }
        self.id = id.clone();
        self.saving = None;
        self.end = Some(End::Unreadable(None));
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
            Some(End::Failed(error) | End::Unreadable(Some(error))) => Some(error),
            _ => None,
        }
    }

    pub(super) fn forget_end_error(&mut self) {
        self.end.take_if(|end| matches!(end, End::Failed(_)));
    }

    /// As que entraram mais de uma vez na leva, com o total de cópias de cada uma.
    pub(super) fn many(&self) -> Vec<(&Print, u32)> {
        let mut many: Vec<(&Print, u32, u32)> = Vec::new();
        for entry in self.entries.iter().filter(|entry| entry.has_copy()) {
            let Some(entered) = entry.entered() else {
                continue;
            };
            let mut known = many.iter_mut();
            match known.find(|(print, ..)| is_same_print(print, &entered.print)) {
                Some((_, copies, times)) => {
                    *copies += entry.copies;
                    *times += 1;
                }
                None => many.push((&entered.print, entry.copies, 1)),
            }
        }
        let many = many.into_iter().filter(|(.., times)| *times > 1);
        many.map(|(print, copies, _)| (print, copies)).collect()
    }

    /// A resposta do fim desta leva. Diz se ela terminou: a de outra não toca nesta.
    pub(super) fn ended(&mut self, id: &BatchId, answer: Result<(), StoreError>) -> bool {
        // De uma leva que já se sabe terminada não se volta.
        if self.id != *id || !self.is_ending() || self.is_over() {
            return false;
        }
        match answer {
            Ok(()) => *self = self.following(),
            // Fechar de novo não faz mal: a que já fechou responde igual.
            Err(error) if self.end == Some(End::Closing) => {
                self.end = Some(End::Unreadable(Some(error)));
            }
            // Se uma vez não se soube, a recusa de agora não diz o que houve antes.
            Err(error) if self.is_asking_end() || is_unsure(&error) => {
                self.end = Some(End::Unsure);
            }
            Err(error) => self.end = Some(End::Failed(error)),
        }
        !self.is_loaded()
    }

    /// O nome de sempre e, se foi outro que se leu, o impresso.
    pub(super) fn named(&mut self, reading: u32, name: String, title: Option<&str>) {
        // O leitor conta do 1.
        if reading == 0 {
            return;
        }
        let at = self.at(reading);
        let entry = &mut self.entries[at];
        let is_open = entry.state.is_none() || entry.stage == Stage::Waiting;
        if !is_open || entry.name.is_some() {
            return;
        }
        entry.title = title.and_then(|title| front_name(title, &name));
        entry.name = Some(name);
        // A que saiu sem nada lido: agora falta só a edição.
        let no = entry.no;
        if entry.state.take().is_some() {
            self.give_up(no);
        } else {
            self.changed(no);
        }
    }

    /// A câmera não ficou vazia desde aquela leitura. Só vale antes da decisão desta.
    pub(super) fn unbroken(&mut self, reading: u32, from: u32) {
        if from == 0 || from > reading {
            return;
        }
        let from = self.base + from;
        let at = self.at(reading);
        let entry = &mut self.entries[at];
        if entry.state.is_none() || entry.stage == Stage::Waiting {
            entry.read.unbroken_from = Some(from);
            let no = entry.no;
            self.changed(no);
        }
    }

    /// A carta saiu. Mesmo sem nada lido, ela fica na leva.
    pub(super) fn gone(&mut self, reading: u32) {
        if reading > 0 {
            let at = self.at(reading);
            self.give_up(self.entries[at].no);
        }
    }

    /// A pergunta que está aberta na tela, se há uma.
    pub(super) fn hold(&mut self, no: Option<u32>) {
        self.held = no;
    }

    /// A resposta final, que pode vir de novo, melhor. A que já se resolveu não muda, nem a que a pessoa
    /// respondeu, nem a pergunta que ela tem aberta.
    pub(super) fn decide(&mut self, reading: u32, decision: Decision) {
        if reading == 0 {
            return;
        }
        // A provisória só diz que há uma carta ali.
        let at = self.at(reading);
        if !decision.is_final {
            return;
        }
        let is_free = self.held != Some(self.entries[at].no);
        let entry = &mut self.entries[at];
        let is_open = match &entry.state {
            None => true,
            Some(CardState::Unread) => is_free,
            Some(CardState::Ask(_)) => is_free && entry.stage != Stage::Told,
            _ => false,
        };
        if !is_open {
            return;
        }
        let mut read = ReadMarks {
            unbroken_from: entry.read.unbroken_from,
            ..marks(&decision)
        };
        // O sinal que veio antes da resposta, ou numa leitura de antes, continua de pé.
        for mark in entry.read.told.proxies() {
            read.told.add_proxy(mark);
        }
        // A regra que não a deixou ler muda de um quadro para o outro, e não interessa.
        let is_same_read = entry.read.prints == read.prints
            && entry.read.told.lang == read.told.lang
            && entry.read.told.maybe_foil == read.told.maybe_foil;
        let title = decision.title.clone();
        let (name, mut state) = judge(decision, &read, &entry.defaults, entry.is_proxy_chosen);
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
        // Do que já se perguntava, só serve a resposta que diz mais.
        let is_worse = entry.stage == Stage::Read
            && match (&entry.state, &state) {
                (Some(CardState::Ask(old)), CardState::Ask(new)) => {
                    let lang = &read.told.lang;
                    let is_new_lang = lang.is_some() && *lang != entry.read.told.lang;
                    !is_better(old, new, entry.read.has_more(), is_new_lang)
                }
                (Some(CardState::Ask(_)), CardState::Unread) => true,
                _ => false,
            };
        if is_unread && is_same_read || is_worse {
            // A lista fica, e o palpite não: vale o da última resposta, se a primeira é a mesma.
            if let (Some(CardState::Ask(old)), CardState::Ask(new)) = (&entry.state, &state) {
                let firsts = old.prints.first().zip(new.prints.first());
                let is_same = firsts.is_some_and(|(old, new)| is_same_print(old, new));
                let is_likely = is_same && read.told.is_first_likely;
                if entry.read.told.is_first_likely != is_likely {
                    entry.read.told.is_first_likely = is_likely;
                    let no = entry.no;
                    self.changed(no);
                }
            }
            return;
        }
        let no = entry.no;
        entry.read = read;
        entry.stage = Stage::Read;
        // Sem outro na decisão, vale o que se leu antes, se a carta é a mesma.
        entry.title = match (title, &name) {
            (Some(title), Some(name)) => front_name(&title, name),
            (None, Some(_)) if entry.name == name => entry.title.take(),
            _ => None,
        };
        entry.name = name;
        entry.state = Some(state);
        if let Some(CardState::In(card)) = &entry.state {
            entry.image.entered(entry.name.as_ref(), card);
            entry.copies = 1;
            entry.is_auto = true;
        }
        self.changed(no);
    }

    pub(super) fn add_one(&mut self, no: u32) {
        if let Some(entry) = self.get_mut(no)
            && entry.entered().is_some()
        {
            entry.copies = (entry.copies + 1).min(MAX_QUANTITY);
            self.changed(no);
        }
    }

    pub(super) fn undo(&mut self, no: u32) {
        if let Some(entry) = self.get_mut(no) {
            entry.copies = 0;
            self.changed(no);
        }
    }

    /// A leitura desta não vale: ela sai, se entrou, ou não entra.
    pub(super) fn cancel(&mut self, no: u32) {
        if self.get(no).is_some_and(|entry| entry.entered().is_some()) {
            self.undo(no);
        } else {
            self.drop_card(no, Out::Dropped);
        }
    }

    /// O número dela para o leitor, se ela é desta abertura da câmera.
    pub(super) fn reading_of(&self, no: u32) -> Option<u32> {
        no.checked_sub(self.base).filter(|reading| *reading > 0)
    }

    /// A câmera abriu, e as leituras daqui em diante são desta abertura.
    pub(super) fn opened(&mut self, opening: u64) {
        self.opening = Some(opening);
    }

    /// O que dizer ao leitor da imagem desta, se mudou. A que não tem cópia fica como estava.
    pub(super) fn image_ask(&mut self, no: u32) -> Option<ImageAsk> {
        let reading = self.reading_of(no)?;
        let entry = self.get_mut(no)?;
        if entry.entered().is_some() && entry.copies == 0 {
            return None;
        }
        let (name, state) = (entry.name.as_ref(), entry.state.as_ref());
        entry.image.ask([no, reading], name, state, entry.is_auto)
    }

    /// O mesmo, da que a pessoa mandou ler de novo.
    pub(super) fn image_reread(&mut self, no: u32) -> Option<ImageAsk> {
        let reading = self.reading_of(no)?;
        self.get_mut(no)?.image.reread([no, reading])
    }

    /// O leitor não guardou a imagem desta.
    pub(super) fn image_failed(&mut self, no: u32, opening: u64) {
        if self.opening == Some(opening)
            && let Some(entry) = self.get_mut(no)
        {
            entry.image.failed();
        }
    }

    /// Dá para mandar ler esta de novo? Só a que tem resposta, e não se recusou.
    pub(super) fn can_reread(&self, no: u32) -> bool {
        let is_read = self.get(no).is_some_and(|entry| match entry.state {
            Some(CardState::In(_)) => entry.copies > 0,
            Some(CardState::Ask(_) | CardState::Twin(_) | CardState::Unread) => true,
            _ => false,
        });
        is_read && self.reading_of(no).is_some()
    }

    /// A pessoa mandou ler de novo: esta sai, e a leitura nova não se compara com ela.
    pub(super) fn refuse(&mut self, no: u32) {
        self.refused.push(no);
        self.cancel(no);
    }

    /// Um gesto da pessoa, que o "Desfazer" volta inteiro: também as que mudaram por causa dele,
    /// como a que era a mesma da que saiu.
    pub(super) fn gesture(&mut self, act: impl FnOnce(&mut Self)) {
        let newest = self.current().map_or(0, |entry| entry.no);
        let refused = self.refused.len();
        let before = self.entries.iter().map(|entry| Before {
            no: entry.no,
            card: entry.wanted(),
            title: entry.title.clone(),
            stage: entry.stage,
            is_auto: entry.is_auto,
            after: None,
        });
        let before: Vec<_> = before.collect();
        act(self);
        let changed = before.into_iter().filter_map(|mut before| {
            let entry = self.get(before.no)?;
            before.after = Some((entry.state.clone(), entry.copies));
            (entry.wanted() != before.card).then_some(before)
        });
        let changed: Vec<_> = changed.collect();
        if !changed.is_empty() {
            self.last = changed;
            self.gestures = self.gestures.wrapping_add(1);
            self.until = (self.refused.len() > refused).then_some(newest);
        }
    }

    /// Há um gesto para desfazer, e nada mexeu nas cartas dele depois?
    pub(super) fn can_undo(&self) -> bool {
        let is_still = |before: &Before| {
            self.get(before.no).is_some_and(|entry| {
                entry.block.is_none()
                    && before.after.as_ref() == Some(&(entry.state.clone(), entry.copies))
            })
        };
        // Depois da que se mandou ler de novo já veio outra: voltar a de antes poria a mesma carta
        // duas vezes na leva.
        let is_reread = self
            .until
            .is_some_and(|until| self.current().is_some_and(|entry| entry.no > until));
        !self.last.is_empty() && !is_reread && self.last.iter().all(is_still)
    }

    /// O número do último gesto.
    pub(super) const fn gestures(&self) -> u32 {
        self.gestures
    }

    /// As cartas do último gesto.
    pub(super) fn last_nos(&self) -> Vec<u32> {
        self.last.iter().map(|before| before.no).collect()
    }

    /// Volta o último gesto. Diz de quantas cartas era.
    pub(super) fn undo_last(&mut self) -> usize {
        if !self.can_undo() {
            return 0;
        }
        let last = mem::take(&mut self.last);
        for before in &last {
            self.refused.retain(|no| *no != before.no);
            let Some(entry) = self.get_mut(before.no) else {
                continue;
            };
            entry.stage = before.stage;
            entry.is_auto = before.is_auto;
            if let Some(card) = before.card.clone() {
                // O que o leitor viu depois do gesto continua valendo.
                let marks = entry.read.told.proxies();
                entry.show(card);
                entry.title.clone_from(&before.title);
                for mark in marks {
                    entry.see_proxy(mark);
                }
            } else {
                // Esperava o leitor, que pode já não responder: fica com o que se leu.
                entry.state = None;
                self.give_up(before.no);
            }
            self.touch(before.no);
        }
        self.review();
        last.len()
    }

    /// A mesma resposta para todas estas. A que não a aceita fica como está.
    pub(super) fn answer_all(&mut self, nos: &[u32], answer: &Answer) {
        for no in nos {
            match answer {
                Answer::Lang(lang) => self.answer_lang(*no, lang),
                Answer::Finish(finish) => {
                    if let Some(entered) = self.finish_choice(*no, *finish) {
                        self.pick(*no, entered, true);
                    }
                }
                Answer::Copies => {
                    let seen = self.seen(*no);
                    self.count_copies(&seen, u32::try_from(seen.len()).unwrap_or(u32::MAX));
                }
            }
        }
    }

    fn finish_choice(&self, no: u32, finish: CardFinish) -> Option<Entered> {
        let entry = self.get(no)?;
        let question = entry.question();
        let question = question.filter(|asked| asked.asked == AskWhat::Finish)?;
        let mut choices = entry.choices(question).into_iter();
        choices.find(|one| one.finish == finish)
    }

    /// Quais destas aceitam a resposta.
    pub(super) fn that_accept(&self, nos: &[u32], answer: &Answer) -> Vec<u32> {
        let accepts = |no: &u32| match answer {
            Answer::Lang(lang) => self.get(*no).is_some_and(|entry| {
                let choices = entry
                    .question()
                    .map_or_default(|asked| entry.choices(asked));
                let mut langs = choices.iter().map(|one| one.lang.as_deref());
                langs.any(|one| one == Some(&**lang))
            }),
            Answer::Finish(finish) => self.finish_choice(*no, *finish).is_some(),
            Answer::Copies => true,
        };
        nos.iter().copied().filter(accepts).collect()
    }

    /// Termina sem as que se conferem: as que não entraram ficam de fora, e as que já estão na coleção
    /// ficam como estão lá.
    pub(super) fn leave_waiting(&mut self) {
        // Deixar uma de fora reabre a que era a mesma dela.
        for _ in 0..=self.entries.len() {
            let waiting = self.entries.iter();
            let waiting = waiting.filter(|entry| entry.missing().is_some());
            let waiting: Vec<_> = waiting.map(|entry| entry.no).collect();
            if waiting.is_empty() {
                break;
            }
            self.leave_these(waiting);
        }
    }

    fn leave_these(&mut self, waiting: Vec<u32>) {
        for no in waiting {
            self.unblock(no, None);
            let Some(entry) = self.get_mut(no) else {
                continue;
            };
            if entry.entered().is_none() {
                self.drop_card(no, Out::Dropped);
            } else if entry.asks_copies() {
                let doubt = mem::take(&mut entry.doubt);
                entry.against.extend(doubt);
                entry.stage = Stage::Told;
                self.changed(no);
            }
        }
    }

    /// Tira uma cópia, se sobra outra.
    pub(super) fn remove_one(&mut self, no: u32) {
        if let Some(entry) = self.get_mut(no)
            && entry.copies > 1
        {
            entry.copies -= 1;
            self.changed(no);
        }
    }

    pub(super) fn set_condition(&mut self, no: u32, condition: CardCondition) {
        if let Some(entry) = self.get_mut(no)
            && let Some(CardState::In(entered)) = &mut entry.state
        {
            entered.condition = condition;
            entry.is_auto = false;
            self.changed(no);
        }
    }

    /// Manda de novo o que não se gravou.
    pub(super) fn retry(&mut self, no: u32) {
        self.touch(no);
    }

    /// Põe de volta a que se desfez, com uma cópia.
    pub(super) fn redo(&mut self, no: u32) {
        if let Some(entry) = self.get_mut(no)
            && entry.entered().is_some()
            && entry.copies == 0
        {
            entry.copies = 1;
            self.changed(no);
        }
    }

    /// Marca só esta como proxy, ou tira a marca. A da pergunta espera a resposta nos padrões dela,
    /// e a coleção não muda.
    pub(super) fn set_proxy(&mut self, no: u32, is_proxy: bool) {
        let Some(entry) = self.get_mut(no) else {
            return;
        };
        match &mut entry.state {
            Some(CardState::In(entered)) => {
                entered.proxy = is_proxy;
                entry.is_auto = false;
            }
            Some(CardState::Ask(_)) => entry.defaults.proxy = is_proxy,
            _ => return,
        }
        entry.is_proxy_chosen = true;
        self.changed(no);
    }

    /// Um sinal de proxy que o leitor deu à parte da resposta. O certo marca a carta, se é da
    /// impressão que entrou e a pessoa não mexeu na marca; os outros só se dizem.
    pub(super) fn marked(&mut self, reading: u32, mark: ProxyMark) {
        if reading == 0 {
            return;
        }
        let at = self.at(reading);
        let entry = &mut self.entries[at];
        if entry.read.told.proxies().contains(&mark) {
            return;
        }
        let can_mark = mark.sign == ProxySign::Certain
            && !entry.is_proxy_chosen
            // De mais de uma cópia, não se sabe qual ele viu.
            && entry.copies <= 1
            && entry.is_quiet();
        if can_mark
            && let Some(entered) = entry.state.as_mut().and_then(CardState::entered_mut)
            && is_mark_of(&mark, &entered.print)
        {
            entered.proxy = true;
        }
        entry.see_proxy(mark);
        // O que falhou, ou espera a pessoa, só se manda de novo quando ela disser.
        if entry.is_quiet() {
            let no = entry.no;
            self.changed(no);
        }
    }

    /// A pessoa disse se é proxy: era só o que faltava.
    pub(super) fn answer_proxy(&mut self, no: u32, is_proxy: bool) {
        let Some(entry) = self.get_mut(no) else {
            return;
        };
        let question = entry.question();
        let Some(question) = question.filter(|asked| asked.asked == AskWhat::Proxy) else {
            return;
        };
        let Some(entered) = entry.choices(question).into_iter().next() else {
            return;
        };
        entry.stage = Stage::Told;
        entry.is_auto = false;
        entry.is_proxy_chosen = true;
        entry.defaults.proxy = is_proxy;
        entry.copies = 1;
        entry.state = Some(CardState::In(Box::new(Entered {
            proxy: is_proxy,
            ..entered
        })));
        self.changed(no);
    }

    /// Troca só o idioma da que entrou, com as mesmas cópias.
    pub(super) fn set_lang(&mut self, no: u32, lang: &str) {
        let Some(entry) = self.get_mut(no) else {
            return;
        };
        if let Some(CardState::In(entered)) = &mut entry.state
            && lang_id(&entered.print, lang).is_some()
        {
            entered.lang = Some(lang.to_owned());
            entry.is_auto = false;
            self.changed(no);
        }
    }

    /// A pessoa disse em que idioma a carta está. Depois disso, só pode faltar se é proxy.
    pub(super) fn answer_lang(&mut self, no: u32, lang: &str) {
        let Some(entry) = self.get_mut(no) else {
            return;
        };
        let question = entry.question();
        let Some(question) = question.filter(|asked| asked.asked == AskWhat::Lang) else {
            return;
        };
        let mut choices = entry.choices(question).into_iter();
        let Some(entered) = choices.find(|one| one.lang.as_deref() == Some(lang)) else {
            return;
        };
        let state = entry.enter(entered);
        entry.stage = Stage::Told;
        entry.is_auto = false;
        entry.state = Some(state);
        self.changed(no);
    }

    /// Falta dizer o acabamento da edição para a qual se corrige? Vale a regra da busca e, se era
    /// outra edição da mesma carta, não se troca calado um acabamento que a nova não tem.
    pub(super) fn needs_finish(&self, no: u32, entered: &Entered) -> bool {
        self.get(no).is_some_and(|entry| {
            let is_sure = is_sure(&entered.print, &entry.defaults, entry.read.told.maybe_foil);
            let has = finishes(&entered.print);
            entry.card().is_some_and(|old| {
                let is_same_card = old.print.name == entered.print.name;
                !is_sure || is_same_card && has.len() > 1 && !has.contains(&old.finish)
            })
        })
    }

    /// A pessoa escolheu a edição, ou só o acabamento: responde à pergunta, ou corrige a que já se
    /// sabia qual era, com as mesmas cópias. Não diz quantas são.
    pub(super) fn pick(&mut self, no: u32, entered: Entered, is_finish: bool) {
        let Some(entry) = self.get_mut(no) else {
            return;
        };
        // A marca pode ter mudado depois de as opções aparecerem.
        let entered = Entered {
            proxy: entry.proxy_if(&entered.print),
            ..entered
        };
        let is_sure = is_sure(&entered.print, &entry.defaults, entry.read.told.maybe_foil);
        let open = entry.open_langs(&entered.print);
        // O acabamento passa a ser o que a pessoa disse, e a estrela já não o muda.
        entry.read.told.is_foil = false;
        entry.stage = Stage::Told;
        entry.is_auto = false;
        entry.name = Some(entered.print.name.clone());
        // A que era a mesma de outra já não é: as cópias se perguntam de novo.
        entry.same_as = None;
        entry.state = Some(match entry.state {
            Some(CardState::Twin(_)) => CardState::Twin(Box::new(entered)),
            Some(CardState::In(_)) => CardState::In(Box::new(entered)),
            _ if (is_sure || is_finish) && !open.is_empty() => {
                CardState::Ask(lang_question(entered))
            }
            _ if is_sure || is_finish => entry.enter(entered),
            _ => CardState::Ask(Question {
                asked: AskWhat::Finish,
                prints: vec![entered.print],
                ..entry.ask_edition()
            }),
        });
        self.changed(no);
    }

    /// Quantas destas leituras são outra cópia. As demais são a mesma de uma que já está na leva ou,
    /// sem ela, ficam de fora. Só vale se nada mudou no que a pessoa via.
    pub(super) fn count_copies(&mut self, seen: &Seen, copies: u32) {
        let is_seen = seen.first().is_some_and(|one| self.seen(one.no) == *seen);
        if !is_seen {
            return;
        }
        for (at, one) in (0..).zip(seen) {
            let same = self.same_as(one.no);
            let Some(entry) = self.get_mut(one.no) else {
                continue;
            };
            entry.stage = Stage::Told;
            let Some(state) = entry.state.take() else {
                continue;
            };
            let doubt = mem::take(&mut entry.doubt);
            entry.state = Some(match (state, same) {
                (CardState::Twin(entered) | CardState::In(entered), _) if at < copies => {
                    entry.copies = entry.copies.max(1);
                    entry.against.extend(doubt);
                    CardState::In(entered)
                }
                (CardState::In(entered), Some(of)) => {
                    entry.copies = 0;
                    entry.same_as = Some(of);
                    CardState::Same(Box::new(CardState::Twin(entered)))
                }
                (state, Some(of)) => {
                    entry.same_as = Some(of);
                    CardState::Same(Box::new(state))
                }
                (_, None) => {
                    entry.copies = 0;
                    CardState::Out(Out::Dropped)
                }
            });
            self.touch(one.no);
        }
        self.review();
    }

    /// Deixa de fora a que não entrou.
    pub(super) fn drop_card(&mut self, no: u32, why: Out) {
        if let Some(entry) = self.get_mut(no)
            && entry.entered().is_none()
        {
            entry.stage = Stage::Told;
            entry.state = Some(CardState::Out(why));
            self.changed(no);
        }
    }

    /// A resposta a quem mexeu na linha da coleção: o "sim", com a linha que a pessoa viu, ou deixar
    /// como está. O "sim" a outra linha não vale.
    pub(super) fn unblock(&mut self, no: u32, take_anyway: Option<&LineSeen>) {
        if let Some(entry) = self.get_mut(no)
            && let Some(block) = &entry.block
            && take_anyway.is_none_or(|seen| block.seen().as_ref() == Some(seen))
        {
            entry.block = None;
            entry.take_anyway = take_anyway.cloned();
            if take_anyway.is_none()
                && let Some(stored) = entry.stored.clone()
            {
                // Ter mexido na marca de proxy vale daí em diante, ainda que ela não mude.
                let is_proxy_chosen = entry.is_proxy_chosen;
                let marks = entry.read.told.proxies();
                entry.show(stored);
                entry.is_proxy_chosen |= is_proxy_chosen;
                for mark in marks {
                    entry.read.told.add_proxy(mark);
                }
            }
            self.changed(no);
        }
    }

    /// O pedido que falta mandar desta carta. Um por vez: o que mudar no meio vai no seguinte.
    pub(super) fn next_write(&mut self, no: u32) -> Option<BatchAsk> {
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
        let mut card = entry.wanted()?;
        if take_anyway == Some(LineSeen::Gone) {
            // As cópias não estão mais lá. Primeiro a leva fica sem elas, e as que se querem entram
            // no pedido seguinte, como novas.
            card.copies = 0;
        }
        let sending = Sending {
            no,
            seen: entry.seen,
            is_auto: entry.is_auto,
            take_anyway,
            as_it_was: entry.was.is_some() && entry.was.as_ref() == card.entered(),
        };
        let ask = bank::ask(&card, sending);
        entry.writing = Some(card);
        if entry.was_outdated() {
            entry.found = None;
        }
        Some(ask)
    }

    /// A resposta do banco, com as impressões da carta que ela trouxer. Diz se há mais o que mandar.
    pub(super) fn wrote(
        &mut self,
        no: u32,
        answer: Result<Kept, StoreError>,
        prints: &[Print],
    ) -> bool {
        let defaults = self.defaults.clone();
        let Some(entry) = self.get_mut(no) else {
            return false;
        };
        let Some(sent) = entry.writing.take() else {
            return false;
        };
        let mut returned = None;
        let has_more = match answer {
            Ok(Kept::Done { card, .. }) => {
                // Com as mesmas cópias, o banco não procurou a linha.
                let is_same = entry
                    .stored
                    .as_ref()
                    .is_some_and(|old| old.copies == sent.copies && old.state == sent.state);
                entry.found.take_if(|_| !is_same);
                returned = entry.keep(sent, &card, prints);
                entry.lost = None;
                !entry.is_settled()
            }
            Ok(Kept::Outdated { card: None }) => {
                // "Tentar" a manda como nova.
                entry.seen = None;
                entry.stored = None;
                entry.was = None;
                entry.lost = None;
                entry.found = Some(Found::Missing);
                entry.error = Some(StoreError::NotFound);
                false
            }
            Ok(Kept::Outdated { card: Some(card) }) => {
                let lost = entry.lost.take();
                if let Some(lost) = lost.filter(|lost| bank::is_kept(lost, &card)) {
                    // Era o pedido sem resposta, que entrou. O de agora continua valendo.
                    returned = entry.keep(lost, &card, prints);
                    !entry.is_settled()
                } else {
                    let chosen = entry.is_proxy_chosen.then(|| entry.is_proxy());
                    entry.take(bank::kept(*card, &defaults, prints));
                    // A marca que ficou pode não ser a que a pessoa escolheu: essa se perdeu.
                    entry.is_proxy_chosen |= chosen == Some(entry.is_proxy());
                    entry.found = Some(Found::Other);
                    !entry.is_settled()
                }
            }
            Ok(Kept::LineTouched { .. } | Kept::PlaceLost) if entry.take_back_mark() => {
                entry.lost = None;
                !entry.is_settled()
            }
            Ok(Kept::LineGone) if entry.take_back_mark() => {
                entry.lost = None;
                entry.found = Some(Found::NoLine);
                !entry.is_settled()
            }
            Ok(Kept::LineTouched { line }) => {
                entry.lost = None;
                entry.block = Some(Block::Touched(line));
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
            Err(StoreError::UnreadableBatch(id)) => {
                self.found_unreadable(&id);
                false
            }
            Err(error) => {
                let is_unsure = is_unsure(&error);
                let has_mark = sent.state.entered().is_some_and(|sent| sent.proxy);
                // A marca do leitor não espera o "Tentar", que é de outra coisa. A que pode ter
                // entrado continua.
                if !is_unsure || !has_mark {
                    entry.take_back_mark();
                }
                if is_unsure {
                    entry.lost = Some(sent);
                }
                if !entry.is_settled() {
                    entry.error = Some(error);
                }
                false
            }
        };
        self.review();
        self.follow_line(no, returned);
        has_more
    }

    /// O último gesto também passa a falar da linha como ela estava.
    fn follow_line(&mut self, no: u32, returned: Option<(Entered, Entered)>) {
        let last = self.last.iter_mut().find(|before| before.no == no);
        if let (Some(last), Some((sent, line))) = (last, returned) {
            last.follow(&sent, &line);
        }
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

/// A pergunta nova diz mais que a de antes? Tem menos opções, ou as mesmas e um idioma que não se
/// tinha lido, ou já não é da edição.
fn is_better(old: &Question, new: &Question, has_more: bool, is_new_lang: bool) -> bool {
    let is_edition = |one: &Question| matches!(one.asked, AskWhat::Edition | AskWhat::Token);
    if !is_edition(old) {
        return false;
    }
    // Se havia outras além destas, a de agora pode ser uma delas, da mesma carta.
    let is_known = |one: &Print| {
        let mut prints = old.prints.iter();
        prints.any(|print| is_same_print(print, one) || has_more && print.name == one.name)
    };
    let is_part = old.prints.is_empty() || new.prints.iter().all(is_known);
    let (now, before) = (new.prints.len(), old.prints.len());
    let is_less = before == 0 || now < before || is_new_lang && now == before;
    is_part && !new.prints.is_empty() && (is_less || !is_edition(new))
}

fn question(asked: AskWhat, prints: Vec<Print>) -> Question {
    Question {
        asked,
        prints,
        lang: None,
        finish: None,
    }
}

/// Só falta o idioma e, depois dele, talvez se é proxy.
fn lang_question(entered: Entered) -> Question {
    Question {
        finish: Some(entered.finish),
        ..question(AskWhat::Lang, vec![entered.print])
    }
}

/// Só falta saber se é proxy.
fn proxy_question(entered: Entered) -> Question {
    Question {
        lang: entered.lang,
        finish: Some(entered.finish),
        ..question(AskWhat::Proxy, vec![entered.print])
    }
}

fn clue_name(clue: ProxyClue) -> &'static str {
    match clue {
        ProxyClue::ModernFooter => "rodapé moderno em carta antiga",
        ProxyClue::Printed => "escrito na carta",
    }
}

/// O que se guarda da leitura, seja qual for a resposta.
fn marks(decision: &Decision) -> ReadMarks {
    let prints = match &decision.outcome {
        Outcome::Enter(print) | Outcome::AskProxy(print) => vec![(**print).clone()],
        Outcome::AskPrint { prints, .. } => prints.clone(),
        Outcome::AskFinish { prints } => prints.to_vec(),
        _ => Vec::new(),
    };
    ReadMarks {
        told: BatchReading::of(decision),
        prints,
        unbroken_from: None,
    }
}

fn is_same_print(one: &Print, other: &Print) -> bool {
    (&one.name, &one.set, &one.number) == (&other.name, &other.set, &other.number)
}

fn find(entries: &[Entry], no: u32) -> Result<usize, usize> {
    entries.binary_search_by_key(&no, |entry| entry.no)
}

/// Vão para a mesma linha da coleção? Sem o idioma lido, vale o inglês, que é o que entraria.
fn is_equal((one, other): (&Entered, &Entered)) -> bool {
    let line = |one: &Entered| {
        let lang = one.lang.as_deref().unwrap_or(ENGLISH).to_owned();
        let place = one.location.clone();
        (lang, one.finish, one.condition, one.proxy, place)
    };
    is_same_print(&one.print, &other.print) && line(one) == line(other)
}

/// Em que acabamentos a impressão saiu. Sem saber, só comum.
fn finishes(print: &Print) -> Vec<CardFinish> {
    if print.finishes.is_empty() {
        vec![CardFinish::Nonfoil]
    } else {
        print.finishes.clone()
    }
}

/// O id desta impressão neste idioma. Sem ele não há o que gravar.
pub(super) fn lang_id<'a>(print: &'a Print, lang: &str) -> Option<&'a str> {
    let mut langs = print.langs.iter();
    let known = langs.find(|known| known.lang == lang && known.id.is_some());
    known?.id.as_deref()
}

/// O que se leu na carta diz um idioma que esta impressão não tem? O leitor manda o idioma, também
/// quando só há um possível, ou os que podem ser. Sem nenhum, o nome é de um que falta nela.
fn is_other_lang(read: &ReadMarks, print: &Print) -> bool {
    let has = |lang: &String| lang_id(print, lang).is_some();
    match &read.told.lang {
        Some(lang) => !has(lang),
        None => read.told.maybe_langs.is_empty() || !read.told.maybe_langs.iter().all(has),
    }
}

/// O idioma lido ou, sem ele, o da leva. `None` se nem um nem outro: a tela pergunta.
fn likely_lang(read: &ReadMarks, defaults: &Defaults) -> Option<String> {
    let lang = read.told.lang.as_ref();
    lang.or(defaults.lang.as_ref()).cloned()
}

/// Os idiomas que esta impressão pode ter, se nada disse qual: os que o leitor deu, ou o inglês e o
/// português, menos os que ela não tem. Se não tem nenhum deles, todos os dela.
fn open_langs(read: &ReadMarks, print: &Print) -> Vec<String> {
    let maybe = read.told.maybe_langs.iter().map(|lang| &**lang);
    let mut maybe: Vec<&str> = maybe.collect();
    if maybe.is_empty() {
        maybe = vec![ENGLISH, PORTUGUESE];
    }
    let langs = || print.langs.iter().map(|known| &*known.lang);
    maybe.retain(|lang| langs().any(|own| own == *lang));
    if maybe.is_empty() {
        maybe = langs().filter(|lang| !lang.is_empty()).collect();
    }
    maybe.into_iter().map(str::to_owned).collect()
}

/// Os padrões de quem nunca escolheu: sem local, nova, e o acabamento automático. O idioma que não se
/// lê, pergunta-se.
fn first_defaults() -> Defaults {
    Defaults {
        is_finish_auto: true,
        ..Defaults::default()
    }
}

/// O acabamento da leva, se ela tem um. No automático, sem a estrela, é a comum.
fn wanted_finish(defaults: &Defaults) -> Option<CardFinish> {
    let auto = defaults.is_finish_auto.then_some(CardFinish::Nonfoil);
    defaults.finish.or(auto)
}

/// O acabamento, para quem não perguntar: o da leva, se a impressão saiu nele.
fn likely(print: &Print, defaults: &Defaults) -> CardFinish {
    let finishes = finishes(print);
    let wanted = wanted_finish(defaults).unwrap_or(CardFinish::Nonfoil);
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
    let is_wanted = wanted_finish(defaults).is_some_and(|wanted| {
        let shiny = finishes.iter().filter(|one| **one != CardFinish::Nonfoil);
        let is_clear = !maybe_foil || wanted != CardFinish::Nonfoil && shiny.count() == 1;
        finishes.contains(&wanted) && is_clear
    });
    finishes.len() == 1 || is_wanted
}

/// O acabamento que o leitor provou pela estrela: o único brilhante da impressão. "Comuns" é escolha da
/// pessoa, e a proxy traz a estrela da original.
fn star_finish(read: &ReadMarks, print: &Print, defaults: &Defaults) -> Option<CardFinish> {
    let is_denied = defaults.proxy || defaults.finish == Some(CardFinish::Nonfoil);
    if !read.told.is_foil || is_denied {
        return None;
    }
    let shiny = finishes(print).into_iter();
    let mut shiny = shiny.filter(|one| *one != CardFinish::Nonfoil);
    shiny.next().filter(|_| shiny.next().is_none())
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

/// O que cada opção da pergunta grava. A que não se conhece no idioma lido vai em inglês ou, sem
/// ele, no que houver, e a tela o diz. A que não tem id nenhum não dá para gravar, e fica de fora.
pub(super) fn choices(question: &Question, defaults: &Defaults) -> Vec<Entered> {
    let entered = |print: &Print, finish| {
        let read = question.lang.as_deref().unwrap_or(ENGLISH);
        let mut langs = [read, ENGLISH]
            .into_iter()
            .chain(print.langs.iter().map(|known| &*known.lang));
        let lang = langs.find(|lang| lang_id(print, lang).is_some())?;
        Some(Entered {
            print: print.clone(),
            finish,
            lang: Some(lang.to_owned()),
            condition: defaults.condition,
            proxy: defaults.proxy,
            location: defaults.location.clone(),
        })
    };
    let prints = question.prints.iter();
    if question.asked == AskWhat::Finish {
        let each = prints.flat_map(|print| {
            let finishes = finishes(print).into_iter();
            finishes.filter_map(move |finish| entered(print, finish))
        });
        return each.collect();
    }
    prints
        .filter_map(|print| {
            let finish = question.finish.unwrap_or_else(|| likely(print, defaults));
            entered(print, finish)
        })
        .collect()
}

/// O nome, se a resposta o traz, e o que fazer.
fn judge(
    decision: Decision,
    read: &ReadMarks,
    defaults: &Defaults,
    is_proxy_chosen: bool,
) -> (Option<String>, CardState) {
    let Decision {
        outcome,
        maybe_foil,
        maybe_token,
        ..
    } = decision;
    let is_doubtful = matches!(outcome, Outcome::AskProxy(_));
    let lang = likely_lang(read, defaults);
    let ask = |asked, prints| {
        CardState::Ask(Question {
            lang: lang.clone(),
            ..question(asked, prints)
        })
    };
    match outcome {
        Outcome::Enter(print) | Outcome::AskProxy(print) => {
            let name = Some(print.name.clone());
            let mut open = Vec::new();
            let mut lang = lang.clone();
            if lang.is_none() {
                open = open_langs(read, &print);
                if open.len() == 1 {
                    lang = open.pop();
                }
            }
            let star = star_finish(read, &print, defaults);
            let state = if maybe_token {
                ask(AskWhat::Token, vec![*print])
            } else if is_other_lang(read, &print) {
                // O da leva não responde por ele, e nada entra calado noutro idioma.
                ask(AskWhat::Edition, vec![*print])
            } else if star.is_none() && !is_sure(&print, defaults, maybe_foil) {
                ask(AskWhat::Finish, vec![*print])
            } else if lang
                .as_ref()
                .is_some_and(|lang| lang_id(&print, lang).is_none())
            {
                // Em inglês, só com a pessoa sabendo.
                ask(AskWhat::Edition, vec![*print])
            } else {
                let question = Question {
                    lang: lang.clone(),
                    finish: star,
                    ..question(AskWhat::Edition, vec![*print])
                };
                let print = &question.prints[0];
                // A pessoa já disse, ou a leva inteira é de proxies.
                let is_open = !defaults.proxy && !is_proxy_chosen;
                let is_certain = is_open && read.proxy_sign(print) == Some(ProxySign::Certain);
                let is_doubt = is_open && (is_doubtful || read.has_proxy_doubt(print));
                let entered = choices(&question, defaults).into_iter().next();
                entered.map_or(CardState::Unread, |mut entered| {
                    if !open.is_empty() {
                        return CardState::Ask(lang_question(entered));
                    }
                    if is_doubt && !is_certain {
                        return CardState::Ask(proxy_question(entered));
                    }
                    entered.proxy |= is_certain;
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
                AskWhat::Token
            } else {
                AskWhat::Edition
            };
            (name.filter(|_| is_one), ask(asked, prints))
        }
        Outcome::AskFinish { prints } => {
            let name = prints[0].name.clone();
            (
                Some(name),
                ask(AskWhat::Finish, bank::finish_prints(&*prints)),
            )
        }
        // Só do modo do nome, que esta tela não pede.
        Outcome::EnterCard(card) => (Some(card.name), ask(AskWhat::Edition, Vec::new())),
        Outcome::AskCard { .. } | Outcome::NoAnswer => (None, CardState::Unread),
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
#[cfg(not(target_arch = "wasm32"))]
mod store_tests;
