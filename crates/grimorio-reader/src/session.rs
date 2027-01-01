//! Uma carta depois da outra: junta os quadros de cada uma e pergunta às regras do núcleo.
//!
//! Nenhum quadro lido se perde: o que não se sabe de quem é vai para as regras só para desmentir.

use std::collections::{BTreeMap, BTreeSet};

use grimorio_core::scan::{
    CardReading, Decision, FrameText, Limits, Moment, Outcome, Print, PrintKind, ProxySign,
    ScanIndex, TextLine, Why,
};
use grimorio_core::storage::StoreError;

use crate::image::Quad;
use crate::sharp::{Lack, Poor};
use crate::watch::{Change, Look, View, Watcher, name_in, piece_in};

/// A carta com menos pontos de altura do que isto não entra sozinha. As fotos reduzidas perguntam mais
/// e repetem mais o mesmo erro; a menor das 160 tem 717. O zoom digital aumenta os pontos sem aumentar
/// o detalhe, e esta conta não o vê.
const MIN_HEIGHT: f32 = 650.0;
/// Daqui até [`MIN_HEIGHT`] a carta ainda entra sozinha, com uma prova a mais: [`CLEAN`] quadros. Entre
/// 550 e 650 pontos, dois quadros da mesma carta já repetiram o mesmo erro de dois sinais.
const NEAR_HEIGHT: f32 = 600.0;
/// Quantos quadros têm de dar, cada um sozinho, a mesma resposta.
const CLEAN: usize = 3;
/// Quantas opções a pergunta traz, como no núcleo.
const MOST: usize = 8;

/// A altura da carta no quadro, em pontos: a média dos dois lados.
#[must_use]
pub fn height_of(card: &Quad) -> f32 {
    let [a, b, c, d] = *card;
    let side = |from: crate::Point, to: crate::Point| (to.x - from.x).hypot(to.y - from.y);
    f32::midpoint(side(a, d), side(b, c))
}

/// A partir de que quadro da leitura se lê a linha da direita, mesmo sem resposta. A maioria das cartas
/// entra antes, e não espera por ela.
const MAKER_FROM: u32 = 3;

/// O que a linha da direita já disse da carta. Não muda o nome, nem a edição, nem se ela entra.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Proxy {
    /// Nada, ou a linha legal, que está nas originais.
    #[default]
    No,
    /// "Proxy" num quadro só, ou outro sinal escrito no rodapé, em quantos forem. A
    /// tela pode sugerir a marca, sem perguntar.
    Once,
    /// "Proxy" em dois quadros e a linha legal em nenhum: a carta leva a marca.
    Certain,
}

/// De quem a linha da direita diz que a carta é.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Maker {
    Proxy,
    Original,
}

/// "Proxy" e "Proxies" inteiros. A rede cola as palavras: "FROGPROXIES" vale. Com um sinal trocado,
/// como "PRONIES", não diz nada.
pub(crate) fn maker_in(text: &str) -> Option<Maker> {
    let text = text.to_lowercase();
    let words = || text.split(|c: char| !c.is_alphanumeric());
    if words().any(|word| word.ends_with("proxy") || word.ends_with("proxies")) {
        return Some(Maker::Proxy);
    }
    let is_legal = text.contains("wizards") || text.contains("coast");
    is_legal.then_some(Maker::Original)
}

/// Sinal escrito de proxy, que só sugere: "proxy" colado a outras letras, "NOT FOR SALE" inteiro e o
/// código que acaba em "-AI". Só no rodapé: há duas cartas com "Proxy" no nome.
pub(crate) fn hints_proxy(text: &str) -> bool {
    let low = text.to_lowercase();
    let letters: String = low.chars().filter(|c| c.is_alphanumeric()).collect();
    let mut words = low.split(|c: char| !c.is_alphanumeric());
    let is_for_sale = ["not", "for", "sale"]
        .iter()
        .all(|own| words.any(|word| word == *own));
    let is_code = |word: &str| {
        let mut parts = word.split('-');
        let code = parts.next().unwrap_or_default();
        let is_upper = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit();
        (3..=4).contains(&code.len()) && code.chars().all(is_upper) && parts.any(|own| own == "AI")
    };
    low.contains("proxy")
        || low.contains("proxies")
        || letters.contains("notforsale")
        || is_for_sale
        || text.split_whitespace().any(is_code)
}

/// Quanto vale o que se leu num quadro, pela altura da carta nele.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Weight {
    /// Prova como sempre.
    Good,
    /// Prova só com [`CLEAN`] quadros iguais.
    Near,
    /// Só desmente.
    Weak,
}

/// Um quadro lido.
#[derive(Debug, Clone, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "cada um é uma pergunta à parte"
)]
pub struct Shot {
    pub at_ms: u64,
    pub found: bool,
    /// A de [`height_of`]. Só vale se a carta foi achada.
    pub height: f32,
    pub name: Vec<TextLine>,
    pub hint: Option<String>,
    pub foot: Vec<TextLine>,
    /// O que se leu de outro rodapé.
    pub other_foot: Vec<TextLine>,
    /// Parece haver duas cartas à vista. O quadro não prova nada.
    pub has_two: bool,
    /// Há alguma caixa de texto, lida ou não.
    pub has_text: bool,
    /// A de [`crate::light`].
    pub light: Option<f32>,
    /// A pior das duas de [`crate::sharpness`]. Só com a carta achada.
    pub sharpness: Option<f32>,
    /// O aparelho tem lanterna, e ela está apagada.
    pub can_light: bool,
    pub view: Option<View>,
}

/// O que um quadro mudou.
#[derive(Debug, Clone)]
pub struct Step {
    /// O número da leitura. Só cresce, e muda a cada carta.
    pub reading: u64,
    pub change: Change,
    /// O número da primeira leitura desde a última vez em que a câmera ficou vazia. Se uma leitura
    /// desta em diante já deu a mesma carta, pode ser outra cópia ou a mesma que não saiu: quem
    /// chama pergunta.
    pub unbroken_from: u64,
    /// Dois quadros seguidos desta leitura com sinal de duas cartas à vista. É só aviso, para a tela
    /// pedir que se separe a carta: não entra em decisão nenhuma.
    pub crowded: bool,
    /// A carta está pequena demais neste quadro, e ele não prova nada: a tela pede para aproximar.
    pub small: bool,
    /// Algum quadro desta leitura trouxe contorno ou nome. Sem isso pode nem haver carta: a estampa da
    /// mesa e a mão também parecem texto.
    pub has_card: bool,
    /// O que falta aos últimos quadros desta leitura. Também é só aviso.
    pub lack: Option<Lack>,
    /// Com o rodapé deste quadro. O que a linha da direita dele diz vem de [`Session::push_maker`].
    pub proxy: Proxy,
    /// `None` se o quadro não é da soma e o prazo não passou.
    pub decision: Option<Decision>,
}

/// O que se leu numa leitura, para saber se a seguinte traz o mesmo rodapé.
#[derive(Debug, Default)]
struct Seen {
    names: Vec<TextLine>,
    numbers: BTreeSet<String>,
}

impl Seen {
    fn add(&mut self, text: &FrameText) {
        for line in &text.name {
            if !self.names.iter().any(|old| old.text == line.text) {
                self.names.push(line.clone());
            }
        }
        self.numbers.extend(numbers_in(text));
    }

    /// O quadro traz um número que já estava no rodapé desta?
    fn has_foot_of(&self, text: &FrameText) -> bool {
        !self.numbers.is_disjoint(&numbers_in(text))
    }
}

/// Os números dos rodapés do quadro, como as regras os entendem: "0050", "050" e "050/302" são o 50.
/// O total não conta. Nem o ano, de "™ & © 2025", que está em toda carta.
fn numbers_in(text: &FrameText) -> BTreeSet<String> {
    let mut all = BTreeSet::new();
    for line in text.footers.iter().flatten() {
        let mut is_total = false;
        let mut rest = &*line.text;
        while let Some(from) = rest.find(|c: char| c.is_ascii_digit()) {
            is_total &= rest[..from].trim().is_empty();
            rest = &rest[from..];
            let end = rest.find(|c: char| !c.is_ascii_digit());
            let (digits, after) = rest.split_at(end.unwrap_or(rest.len()));
            let has_total = after.trim_start().starts_with('/');
            let is_number = has_total || (digits.len() >= 3 && !line.text.contains('&'));
            if is_number && !is_total {
                all.insert(digits.trim_start_matches('0').to_owned());
            }
            is_total = has_total;
            rest = after.trim_start().trim_start_matches('/');
        }
    }
    all
}

/// Quantos quadros dão, cada um sozinho, a mesma resposta.
#[derive(Debug, Default)]
struct Clean {
    times: usize,
    /// Destes, os que trazem também a certeza de proxy.
    proxies: usize,
    /// E os que trazem a estrela de foil.
    foils: usize,
}

#[derive(Debug, Default)]
pub struct Session {
    watcher: Watcher,
    card: CardReading,
    /// A mesma carta, com os quadros fracos valendo como os outros. Só dá a lista da pergunta, e só
    /// existe depois do primeiro deles.
    all: Option<CardReading>,
    /// A mesma carta, com os quadros entre [`NEAR_HEIGHT`] e [`MIN_HEIGHT`] valendo como os bons. Só
    /// existe depois do primeiro deles.
    near: Option<CardReading>,
    /// O que entraria com um quadro sozinho, e quantos quadros dizem cada coisa.
    clean: BTreeMap<Vec<(String, String)>, Clean>,
    reading: u64,
    seq: u64,
    seen: Seen,
    /// A leitura de antes e os quadros sem dono depois dela, cada um até um quadro desta trazer o
    /// rodapé dele.
    before: Vec<Seen>,
    /// Os últimos quadros sem dono.
    loose: Vec<FrameText>,
    /// Desde quando há carta sem resposta.
    since: Option<u64>,
    is_answered: bool,
    /// Quantos quadros seguidos desta leitura parecem ter duas cartas.
    twos: u32,
    poor: Poor,
    /// Quantos quadros esta leitura já teve.
    frames: u32,
    /// O de [`Step::has_card`].
    has_card: bool,
    signs: Signs,
    /// O último quadro é desta leitura, e a linha da direita dele ainda não veio.
    is_open: bool,
    /// As impressões que a pessoa recusou, pela edição e o número do Scryfall.
    refused: Vec<(String, String)>,
}

/// O que os quadros desta leitura disseram de proxy.
#[derive(Debug, Default)]
struct Signs {
    /// Quantos disseram "Proxy".
    proxies: u32,
    /// Algum trouxe a linha legal.
    is_original: bool,
    /// Algum trouxe um sinal que só sugere.
    is_hinted: bool,
}

impl Signs {
    const fn proxy(&self) -> Proxy {
        match self.proxies {
            _ if self.is_original => Proxy::No,
            0 if !self.is_hinted => Proxy::No,
            0 | 1 => Proxy::Once,
            _ => Proxy::Certain,
        }
    }
}

impl Session {
    /// Há carta na câmera, até onde se sabe.
    #[must_use]
    pub const fn is_here(&self) -> bool {
        self.watcher.is_here()
    }

    /// A última leitura que [`Self::push`] abriu.
    #[must_use]
    pub const fn reading(&self) -> u64 {
        self.reading
    }

    /// Esquece tudo da leitura de agora. A carta que ainda está na câmera abre outra no próximo quadro.
    pub fn forget(&mut self) {
        let mut watcher = std::mem::take(&mut self.watcher);
        watcher.forget();
        *self = Self {
            watcher,
            reading: self.reading,
            seq: self.seq,
            refused: std::mem::take(&mut self.refused),
            ..Self::default()
        };
    }

    /// Daqui em diante esta impressão não entra sozinha: se sair, é pergunta. Vale para toda leitura, e
    /// não só para a seguinte: a mesma carta pode sair da câmera por um instante, ou ser mal lida no
    /// meio, e abrir mais de uma.
    pub fn refuse(&mut self, set: String, number: String) {
        self.refused.push((set, number));
    }

    fn is_refused(&self, outcome: &Outcome) -> bool {
        let is_one = |print: &Print| {
            let mut refused = self.refused.iter();
            refused.any(|(set, number)| *set == print.set && *number == print.number)
        };
        match outcome {
            Outcome::Enter(print) | Outcome::AskProxy(print) => is_one(print),
            Outcome::AskFinish { prints } => prints.iter().any(is_one),
            _ => false,
        }
    }

    pub fn push(
        &mut self,
        shot: Shot,
        index: &dyn ScanIndex,
        limits: &Limits,
        today: &str,
    ) -> Result<Step, StoreError> {
        let name = name_in(shot.name.iter().map(|line| &*line.text));
        // "Qu" não é nome, mas é um pedaço de um.
        let piece = shot
            .hint
            .as_deref()
            .or_else(|| Some(&*shot.name.first()?.text));
        let hint = piece.filter(|_| name.is_none()).and_then(piece_in);
        let change = self.watcher.see(Look {
            found: shot.found,
            name,
            hint,
            has_text: shot.has_text || !shot.name.is_empty() || !shot.foot.is_empty(),
            view: shot.view,
        });
        let now = Moment {
            ms: shot.at_ms,
            today,
        };
        let small = shot.found && shot.height < NEAR_HEIGHT;
        // Sem o contorno, a altura é palpite.
        let weight = match shot.height {
            _ if !shot.found => Weight::Weak,
            height if height < NEAR_HEIGHT => Weight::Weak,
            height if height < MIN_HEIGHT => Weight::Near,
            _ => Weight::Good,
        };
        let is_same = matches!(change, Change::Same | Change::Unsure);
        let before = if is_same { self.twos } else { 0 };
        self.twos = if shot.has_two { before + 1 } else { 0 };
        if !matches!(change, Change::Same | Change::Unsure) {
            (self.frames, self.signs) = (0, Signs::default());
            self.has_card = false;
            self.poor = Poor::default();
        }
        self.poor.add(shot.light, shot.sharpness);
        self.frames += 1;
        // O quadro sem dono pode ser de outra carta.
        self.has_card |= change != Change::Unsure && (shot.found || !shot.name.is_empty());
        // O quadro que pode ser de outra carta não diz nada desta.
        self.is_open = !matches!(change, Change::Unsure | Change::Gone) && !shot.has_two;
        self.signs.is_hinted |=
            self.is_open && shot.foot.iter().any(|line| hints_proxy(&line.text));
        self.seq += 1;
        let mut footers = vec![shot.foot, shot.other_foot];
        footers.retain(|foot| !foot.is_empty());
        let text = FrameText {
            seq: self.seq,
            at_ms: shot.at_ms,
            name: shot.name,
            footers,
            only_denies: shot.has_two || change == Change::Unsure,
        };
        let decision = match change {
            Change::Gone => {
                self.since = None;
                self.loose.clear();
                None
            }
            Change::Unsure => {
                if !text.name.is_empty() || !text.footers.is_empty() {
                    self.sum(&text, Weight::Good, index);
                    self.loose.push(text);
                }
                self.answer_late(now, index, limits)?
            }
            Change::New | Change::Back | Change::Again => {
                self.open(shot.at_ms, index);
                self.add(&text, weight, index);
                self.prove(&text, weight, now, index, limits)?;
                Some(self.answer(now, index, limits)?)
            }
            Change::Same => {
                self.loose.clear();
                self.add(&text, weight, index);
                self.prove(&text, weight, now, index, limits)?;
                Some(self.answer(now, index, limits)?)
            }
        };
        Ok(Step {
            reading: self.reading,
            change,
            unbroken_from: self.watcher.unbroken_from(),
            crowded: self.twos > 1,
            small,
            has_card: self.has_card,
            lack: self.poor.lack(shot.can_light),
            proxy: self.signs.proxy(),
            decision,
        })
    }

    /// Vale ler a linha da direita do último quadro? Só depois da resposta, ou do terceiro quadro em
    /// diante, e só até se saber: depois de dois "Proxy", a linha legal já não seria vista. Devolve o número da leitura, que [`Self::push_maker`] pede de volta.
    #[must_use]
    pub fn wants_maker(&self) -> Option<u64> {
        let is_known = self.signs.is_original || self.signs.proxies > 1;
        let is_time = self.is_answered || self.frames >= MAKER_FROM;
        (is_time && self.is_open && !is_known).then_some(self.reading)
    }

    /// A linha da direita do último quadro, com o número que [`Self::wants_maker`] deu. Se a carta já é
    /// outra, não conta. Um quadro só conta uma vez.
    pub fn push_maker(&mut self, reading: u64, line: &TextLine) -> Proxy {
        if self.wants_maker() == Some(reading) {
            self.is_open = false;
            match maker_in(&line.text) {
                Some(Maker::Proxy) => self.signs.proxies += 1,
                Some(Maker::Original) => self.signs.is_original = true,
                None => self.signs.is_hinted |= hints_proxy(&line.text),
            }
        }
        self.signs.proxy()
    }

    /// A resposta que o prazo obriga a dar, sem quadro novo. `None` se ele não passou, se a carta já
    /// teve resposta final ou se não há carta. É da última leitura que [`Self::push`] devolveu.
    pub fn answer_late(
        &mut self,
        now: Moment<'_>,
        index: &dyn ScanIndex,
        limits: &Limits,
    ) -> Result<Option<Decision>, StoreError> {
        let is_due = !self.is_answered && self.is_late(now, limits);
        is_due.then(|| self.answer(now, index, limits)).transpose()
    }

    fn is_late(&self, now: Moment<'_>, limits: &Limits) -> bool {
        self.since
            .is_some_and(|since| now.ms.saturating_sub(since) >= limits.patience_ms)
    }

    fn answer(
        &mut self,
        now: Moment<'_>,
        index: &dyn ScanIndex,
        limits: &Limits,
    ) -> Result<Decision, StoreError> {
        // O prazo já passou, e a pergunta já saiu. O que vier depois precisa das provas inteiras, sem ele.
        let patient = Limits {
            patience_ms: u64::MAX,
            ..limits.clone()
        };
        let is_again = self.is_answered;
        let limits = if is_again { &patient } else { limits };
        let mut decision = self.card.decide(now, index, limits, &[])?;
        let mut is_proved = !proved(&decision.outcome).is_empty();
        if let Some(near) = self.near.as_ref().filter(|_| !is_proved) {
            let mut own = near.decide(now, index, limits, &[])?;
            let prints = proved(&own.outcome);
            let clean = self.clean.get(&prints);
            if let Some(clean) = clean.filter(|clean| clean.times >= CLEAN) {
                // A marca certa e a estrela pedem os mesmos três quadros que a entrada.
                own.is_foil &= clean.foils >= CLEAN;
                if is_sure_proxy(&own) && clean.proxies < CLEAN {
                    own = doubtful(own);
                }
                (decision, is_proved) = (own, true);
            }
        }
        if let Some(all) = self.all.as_ref().filter(|_| !is_proved) {
            let is_final = decision.is_final;
            decision = asked(all.decide(now, index, limits, &[])?, index)?;
            decision.is_final = is_final;
        }
        if self.is_refused(&decision.outcome) {
            decision = asked(decision, index)?;
        }
        // O prazo faz perguntar. O que ia entrar segue as regras do núcleo.
        let is_entry = matches!(decision.outcome, Outcome::Enter(_) | Outcome::EnterCard(_));
        decision.is_final |= !is_entry && self.is_late(now, limits);
        self.is_answered |= decision.is_final;
        Ok(decision)
    }

    /// Começa outra leitura. O prazo só recomeça se a de antes teve resposta.
    fn open(&mut self, at_ms: u64, index: &dyn ScanIndex) {
        self.card = CardReading::default();
        (self.all, self.near) = (None, None);
        self.clean.clear();
        self.reading += 1;
        self.before = vec![std::mem::take(&mut self.seen)];
        if self.is_answered || self.since.is_none() {
            (self.since, self.is_answered) = (Some(at_ms), false);
        }
        for mut text in std::mem::take(&mut self.loose) {
            // O nome só vale se esta leitura trouxer o mesmo rodapé.
            let mut seen = Seen::default();
            seen.add(&text);
            self.before.push(seen);
            text.name.clear();
            if !text.footers.is_empty() {
                self.sum(&text, Weight::Good, index);
            }
        }
    }

    /// Junta o quadro às leituras. O que não vale numa delas só a desmente.
    fn sum(&mut self, text: &FrameText, weight: Weight, index: &dyn ScanIndex) {
        if weight != Weight::Good && !text.only_denies {
            self.all.get_or_insert_with(|| self.card.clone());
        }
        if weight == Weight::Near && !text.only_denies {
            self.near.get_or_insert_with(|| self.card.clone());
        }
        let own = |is_weak| FrameText {
            only_denies: text.only_denies || is_weak,
            ..text.clone()
        };
        if let Some(all) = &mut self.all {
            all.push(text, index);
        }
        if let Some(near) = &mut self.near {
            near.push(&own(weight == Weight::Weak), index);
        }
        self.card.push(&own(weight != Weight::Good), index);
    }

    /// Guarda o que o quadro diria sozinho.
    fn prove(
        &mut self,
        text: &FrameText,
        weight: Weight,
        now: Moment<'_>,
        index: &dyn ScanIndex,
        limits: &Limits,
    ) -> Result<(), StoreError> {
        if weight == Weight::Weak || text.only_denies {
            return Ok(());
        }
        let mut alone = CardReading::default();
        // As regras pedem dois quadros: o mesmo, duas vezes, diz se ele traz a prova inteira.
        for seq in 0..2 {
            let text = FrameText {
                seq,
                ..text.clone()
            };
            alone.push(&text, index);
        }
        let decision = alone.decide(now, index, limits, &[])?;
        let prints = proved(&decision.outcome);
        if !prints.is_empty() {
            let clean = self.clean.entry(prints).or_default();
            clean.times += 1;
            clean.proxies += usize::from(is_sure_proxy(&decision));
            clean.foils += usize::from(decision.is_foil);
        }
        Ok(())
    }

    /// Soma o quadro. Se ele traz o rodapé da leitura de antes, ou o de um quadro sem dono, não se
    /// sabe de qual dos nomes esse rodapé é: o de antes entra como desmentido.
    fn add(&mut self, text: &FrameText, weight: Weight, index: &dyn ScanIndex) {
        let is_its = |before: &mut Seen| before.has_foot_of(text);
        let denied: Vec<_> = self.before.extract_if(.., is_its).collect();
        for before in denied {
            let denied = FrameText {
                seq: self.seq,
                name: before.names,
                footers: Vec::new(),
                only_denies: true,
                ..text.clone()
            };
            self.sum(&denied, Weight::Good, index);
            self.seq += 1;
        }
        let text = FrameText {
            seq: self.seq,
            ..text.clone()
        };
        self.sum(&text, weight, index);
        self.seen.add(&text);
    }
}

fn is_sure_proxy(decision: &Decision) -> bool {
    let mut marks = decision.proxies.iter();
    marks.any(|mark| mark.sign == ProxySign::Certain)
}

/// A mesma resposta com o sinal de proxy em dúvida. Ainda não é a última: outro quadro pode dar a
/// certeza. Se ele não vem, a pergunta sai no prazo, como as outras.
fn doubtful(mut decision: Decision) -> Decision {
    decision.doubt_proxies();
    decision.outcome = match decision.outcome {
        Outcome::Enter(print) => {
            (decision.is_final, decision.is_foil) = (false, false);
            Outcome::AskProxy(print)
        }
        outcome => outcome,
    };
    decision
}

/// As impressões da resposta que não precisa de mais prova, pela edição e pelo número, ou a carta no modo
/// do nome. Vazio se ela não está provada.
fn proved(outcome: &Outcome) -> Vec<(String, String)> {
    let own = |print: &Print| (print.set.clone(), print.number.clone());
    match outcome {
        Outcome::Enter(print) | Outcome::AskProxy(print) => vec![own(print)],
        Outcome::AskFinish { prints } => prints.iter().map(own).collect(),
        Outcome::EnterCard(card) => vec![(String::new(), card.name.clone())],
        _ => Vec::new(),
    }
}

/// O que entraria, como pergunta: a impressão primeiro, e as outras da carta depois, as comuns antes, e
/// da mais nova para a mais velha. A edição não está provada, e o sinal de proxy não passa de dúvida.
pub(crate) fn asked(mut decision: Decision, index: &dyn ScanIndex) -> Result<Decision, StoreError> {
    decision.doubt_proxies();
    let is_one = matches!(decision.outcome, Outcome::Enter(_) | Outcome::AskProxy(_));
    let first: Vec<Print> = match decision.outcome {
        Outcome::Enter(print) | Outcome::AskProxy(print) => vec![*print],
        Outcome::AskFinish { prints } => prints.to_vec(),
        Outcome::EnterCard(card) => {
            decision.outcome = Outcome::AskCard {
                cards: vec![card],
                has_more: false,
            };
            return Ok(decision);
        }
        _ => return Ok(decision),
    };
    let mut others = Vec::new();
    if let Some(print) = first.first() {
        others = index.printings(print.card)?;
    }
    others.retain(|other| !first.contains(other));
    others.sort_by(|a, b| b.released_at.cmp(&a.released_at));
    others.sort_by_key(|print| print.kind != PrintKind::Regular);
    let mut prints = first;
    prints.extend(others);
    let has_more = prints.len() > MOST;
    prints.truncate(MOST);
    decision.outcome = Outcome::AskPrint { prints, has_more };
    decision.why = Why::NeedsAnotherFrame;
    decision.by_choice = false;
    decision.is_first_likely = is_one;
    decision.is_foil = false;
    Ok(decision)
}
