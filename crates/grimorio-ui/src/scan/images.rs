//! A imagem da leitura, que o leitor guarda no aparelho: de quais cartas, e quantas há.

use leptos::{html, prelude::*, task::spawn_local};

use super::{
    CardState, Entered, ImageKept, KeepWhy, KeptImages, RightCard, ScanStores,
    alerts::tell,
    catalog::megabytes,
    send::{open_button, show_again},
    steady::moved,
    view::Desk,
};
use crate::parts::{Button, ButtonKind};
use grimorio_core::storage::StoreError;

/// Por que a imagem de uma carta está guardada, e o que a pessoa disse que ela é.
pub(super) type Keeping = (KeepWhy, Option<RightCard>);

/// O nome e o resto de uma carta que entrou.
type Seen = (Option<String>, Entered);

/// O que fazer com a imagem de uma carta.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ImageAsk {
    no: u32,
    opening: u64,
    reading: u32,
    /// `None` a apaga.
    pub(super) keep: Option<Keeping>,
}

/// Como a imagem de uma carta devia estar.
enum Wish {
    /// Como já está.
    Leave,
    Forget,
    Keep(Keeping),
}

/// O que se sabe da imagem de uma carta, na memória da tela.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct ImageMark {
    /// A abertura da câmera em que ela foi lida. `None` na que veio do banco: o leitor já não a tem.
    opening: Option<u64>,
    /// Como o leitor a pôs na leva sozinho, se pôs.
    read: Option<Seen>,
    /// Ficou para conferir, e não foi ele que a resolveu.
    is_doubt: bool,
    /// A primeira resposta da pessoa à dúvida. Outra depois é correção.
    answer: Option<Seen>,
    /// O que se disse a ele por último.
    told: Option<Keeping>,
    /// O que se disse por último não se guardou: a mudança seguinte diz de novo.
    has_failed: bool,
}

impl ImageMark {
    pub(super) fn of(opening: Option<u64>) -> Self {
        Self {
            opening,
            ..Self::default()
        }
    }

    pub(super) fn entered(&mut self, name: Option<&String>, card: &Entered) {
        self.read = Some((name.cloned(), card.clone()));
    }

    /// Guarda as que ficaram para conferir, respondidas ou não, e as corrigidas. A que só se pergunta
    /// se é outra cópia, não: o leitor soube que carta era. A que saiu da leva fica como estava.
    fn wish(&mut self, name: Option<&String>, state: Option<&CardState>, is_auto: bool) -> Wish {
        match state {
            Some(CardState::Ask(_) | CardState::Unread) => {
                self.is_doubt = true;
                self.answer = None;
                Wish::Keep((KeepWhy::Doubt, None))
            }
            Some(CardState::In(_)) if is_auto => {
                self.is_doubt = false;
                Wish::Forget
            }
            Some(CardState::In(now)) => {
                let is_same = |seen: &Seen| seen.0.as_ref() == name && is_same_card(&seen.1, now);
                let why = match &self.read {
                    Some(read) if !self.is_doubt => {
                        if is_same(read) {
                            return Wish::Forget;
                        }
                        KeepWhy::Corrected
                    }
                    _ => {
                        let first = || (name.cloned(), now.as_ref().clone());
                        if is_same(self.answer.get_or_insert_with(first)) {
                            KeepWhy::Doubt
                        } else {
                            KeepWhy::Corrected
                        }
                    }
                };
                Wish::Keep((why, Some(right(name, now))))
            }
            _ => Wish::Leave,
        }
    }

    /// O que dizer ao leitor, se mudou desde a última vez.
    pub(super) fn ask(
        &mut self,
        [no, reading]: [u32; 2],
        name: Option<&String>,
        state: Option<&CardState>,
        is_auto: bool,
    ) -> Option<ImageAsk> {
        let opening = self.opening?;
        let keep = match self.wish(name, state, is_auto) {
            Wish::Leave => return None,
            Wish::Forget => None,
            Wish::Keep(keep) => Some(keep),
        };
        self.tell(opening, [no, reading], keep)
    }

    /// A pessoa a mandou ler de novo.
    pub(super) fn reread(&mut self, nos: [u32; 2]) -> Option<ImageAsk> {
        self.tell(self.opening?, nos, Some((KeepWhy::Reread, None)))
    }

    fn tell(
        &mut self,
        opening: u64,
        [no, reading]: [u32; 2],
        keep: Option<Keeping>,
    ) -> Option<ImageAsk> {
        if self.told == keep && !self.has_failed {
            return None;
        }
        self.told.clone_from(&keep);
        self.has_failed = false;
        Some(ImageAsk {
            no,
            opening,
            reading,
            keep,
        })
    }

    pub(super) fn failed(&mut self) {
        self.has_failed = true;
    }
}

/// O estado de conservação e o local não são do que se leu.
fn is_same_card(one: &Entered, other: &Entered) -> bool {
    one.print.set == other.print.set
        && one.print.number == other.print.number
        && one.finish == other.finish
        && one.lang == other.lang
        && one.proxy == other.proxy
}

fn right(name: Option<&String>, card: &Entered) -> RightCard {
    RightCard {
        name: name.unwrap_or(&card.print.name).clone(),
        print: Some((card.print.set.clone(), card.print.number.clone())),
        lang: card.lang.clone(),
        finish: Some(card.finish),
        is_proxy: card.proxy,
    }
}

/// Por que a imagem não se guardou, se é algo que a pessoa possa resolver.
fn trouble(kept: &Result<ImageKept, StoreError>) -> Option<&'static str> {
    match kept {
        Ok(ImageKept::Saved | ImageKept::NoFrame) => None,
        Ok(ImageKept::Full) => {
            Some("O espaço das imagens encheu. Apague as guardadas em \"Esta leva\".")
        }
        Ok(ImageKept::NoSpace) => {
            Some("O celular está com pouco espaço: não guardei a imagem desta carta.")
        }
        Err(_) => Some("Não consegui guardar a imagem desta carta."),
    }
}

/// Diz ao leitor, sem esperar nada dele: a leitura segue. O que deu errado se diz uma vez, e não a
/// cada carta.
pub(super) fn send(desk: Desk, ask: ImageAsk, stores: &ScanStores) {
    let ImageAsk {
        no,
        opening,
        reading,
        keep,
    } = ask;
    let Some((why, right)) = keep else {
        let answer = stores.reader.forget_image(opening, reading);
        // Sem ela apagada, sobra uma imagem a mais, que a pessoa pode apagar com as outras.
        spawn_local(async move {
            let _ = answer.await;
        });
        return;
    };
    let answer = stores.reader.keep_image(opening, reading, why, right);
    spawn_local(async move {
        let text = trouble(&answer.await);
        if text.is_some() {
            desk.batch
                .try_update_untracked(|batch| batch.image_failed(no, opening));
        }
        if text.is_some() && desk.told_images.try_get_value() != Some(text) {
            desk.told_images.try_set_value(text);
            if let Some(text) = text {
                tell(desk, text);
            }
        }
    });
}

/// "Corrigidas ou relidas: 3. Em dúvida: 9. Ocupam 5,4 de 100 MB."
fn total(images: KeptImages) -> String {
    let KeptImages {
        corrected,
        doubts,
        bytes,
        limit,
    } = images;
    if corrected + doubts == 0 {
        return "Nenhuma imagem guardada.".to_owned();
    }
    let bytes = megabytes(u32::try_from(bytes).unwrap_or(u32::MAX));
    format!(
        "Corrigidas ou relidas: {corrected}. Em dúvida: {doubts}. Ocupam {bytes} de {} MB.",
        limit / 1_000_000
    )
}

/// Quantas há, e o botão que as apaga.
pub(super) fn images(desk: Desk) -> AnyView {
    let kept = RwSignal::new(None::<Result<KeptImages, StoreError>>);
    let is_asking = RwSignal::new(false);
    let is_deleting = RwSignal::new(false);
    let answer = desk.reader().kept_images();
    spawn_local(async move {
        kept.try_set(Some(answer.await));
    });
    let text = move || match &*kept.read() {
        // No lugar da contagem: os botões não andam.
        Some(Ok(_)) if is_asking.get() => "Apagar todas? Não dá para desfazer.".to_owned(),
        None => "Contando…".to_owned(),
        Some(Ok(images)) => total(*images),
        Some(Err(error)) => format!(
            "Não consegui ver as imagens. {}",
            desk.access.explain(error)
        ),
    };
    let count = Memo::new(move |_| match *kept.read() {
        Some(Ok(images)) => images.corrected + images.doubts,
        _ => 0,
    });
    let sending = desk.sending;
    // O que está saindo não se apaga.
    let is_busy = Signal::derive(move || sending.is_busy());
    let delete = move || {
        if is_deleting.get_untracked() || is_busy.get_untracked() {
            return;
        }
        is_deleting.set(true);
        let answer = desk.reader().delete_images();
        spawn_local(async move {
            let answer = answer.await;
            if answer.is_ok() {
                desk.told_images.try_set_value(None);
            }
            kept.try_set(Some(answer));
            is_asking.try_set(false);
            is_deleting.try_set(false);
        });
    };
    let ask = move |is_on| {
        moved();
        is_asking.set(is_on);
    };
    let buttons = move || {
        if count.get() == 0 {
            return None;
        }
        Some(if is_asking.get() {
            // "Não apagar" fica onde se tocou.
            view! {
                <div class="scan-images-acts">
                    <Button kind=ButtonKind::Outline on_click=move || ask(false)>
                        "Não apagar"
                    </Button>
                    <Button kind=ButtonKind::Danger on_click=delete>
                        {move || if is_deleting.get() { "Apagando…" } else { "Apagar todas" }}
                    </Button>
                </div>
            }
            .into_any()
        } else {
            view! {
                <Button kind=ButtonKind::Outline disabled=is_busy on_click=move || ask(true)>
                    "Apagar as imagens"
                </Button>
            }
            .into_any()
        })
    };
    let can_send = Signal::derive(move || !is_asking.get() && !is_deleting.get());
    let has_any = Memo::new(move |_| count.get() > 0);
    let send = move || has_any.get().then(|| open_button(desk, can_send));
    let (section, title) = (NodeRef::<html::Section>::new(), NodeRef::<html::H2>::new());
    if sending.take_return() {
        show_again(section, title);
    }
    // Diz-se uma vez.
    on_cleanup(move || sending.forget_told());
    view! {
        <section class="scan-images" node_ref=section>
            <h2 node_ref=title tabindex="-1">
                "Imagens das cartas"
            </h2>
            <p>
                "Guardo a imagem das cartas que ficaram para conferir, das que você corrigiu e das que mandou ler de novo, para a leitura melhorar. Elas ficam neste celular, e só vão ao seu computador se você enviar."
            </p>
            <p role="status">{text}</p>
            // Quem ouve já o recebe por `said`.
            {move || sending.told().map(|told| view! { <p class="scan-sent">{told}</p> })}
            {send}
            {buttons}
        </section>
    }
    .into_any()
}
