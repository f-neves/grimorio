//! A janela que pergunta para onde vão as cartas. O que ela mostra vem no pedaço de mudar a
//! coleção.

use leptos::prelude::*;

use super::{Screen, act::what, move_work::MoveWork};
use crate::{deck_code::EditView, dialogs::Placement, part_window::edit_window};

pub(super) fn move_window(screen: Screen) -> AnyView {
    let title = Signal::derive(move || format!("Mover {}", what(&screen.target.read())));
    let draw = Callback::new(move |view: EditView| (view.moving)(MoveWork(screen)));
    let modal = screen.moving();
    let early = Some(screen.may_change());
    edit_window(
        modal,
        title,
        Placement::Sheet,
        "esta janela",
        None,
        early,
        draw,
    )
    .0
}
