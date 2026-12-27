//! Uma carta depois da outra: junta os quadros de cada uma e pergunta às regras do núcleo.

use grimorio_core::scan::{CardReading, Decision, FrameText, Limits, ScanIndex, TextLine};
use grimorio_core::storage::StoreError;

use crate::watch::{Change, Look, View, Watcher, name_in};

/// Um quadro lido.
#[derive(Debug, Clone, Default)]
pub struct Shot {
    pub at_ms: u64,
    pub found: bool,
    pub name: Vec<TextLine>,
    pub foot: Vec<TextLine>,
    pub view: Option<View>,
}

/// O que um quadro mudou.
#[derive(Debug, Clone)]
pub struct Step {
    /// O número da leitura. Só cresce, e muda a cada carta.
    pub reading: u64,
    pub change: Change,
    /// Uma por limite pedido. Vazia se o quadro ficou fora da soma.
    pub decisions: Vec<Decision>,
}

#[derive(Debug, Default)]
pub struct Session {
    watcher: Watcher,
    card: CardReading,
    reading: u64,
    seq: u64,
}

impl Session {
    pub fn push(
        &mut self,
        shot: Shot,
        index: &dyn ScanIndex,
        limits: &[Limits],
    ) -> Result<Step, StoreError> {
        let change = self.watcher.see(Look {
            found: shot.found,
            name: name_in(shot.name.iter().map(|line| &*line.text)),
            has_foot: !shot.foot.is_empty(),
            view: shot.view,
        });
        if matches!(change, Change::New | Change::Back | Change::Again) {
            self.card = CardReading::default();
            self.reading += 1;
        }
        let mut decisions = Vec::new();
        if !matches!(change, Change::Unsure | Change::Gone) {
            self.seq += 1;
            let text = FrameText {
                seq: self.seq,
                at_ms: shot.at_ms,
                name: shot.name,
                footers: vec![shot.foot],
            };
            self.card.push(&text, index);
            for limits in limits {
                decisions.push(self.card.decide(shot.at_ms, index, limits, &[])?);
            }
        }
        Ok(Step {
            reading: self.reading,
            change,
            decisions,
        })
    }
}
