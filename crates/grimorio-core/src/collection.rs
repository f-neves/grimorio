//! Coleção: o que as telas pedem ao banco e o que recebem de volta.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use crate::csv::{CardCondition, CardFinish};
use crate::deck_import::CardZone;
use crate::decks::{DeckCardId, DeckId, Printing};
use crate::import::{ImportConfirmation, ImportOverlap, ImportTotals};
use crate::storage::Reply;
use crate::tags::{TagEdit, TagKey};
use crate::text::normalize_name;
use crate::undo::CollectionUndo;

/// Identificador de um local, um uuid criado no aparelho.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct LocationId(pub String);

/// Identificador de uma linha da coleção, um uuid criado no aparelho.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CollectionCardId(pub String);

/// Que parte da coleção uma chamada olha.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Place {
    Everywhere,
    /// As cartas sem local.
    Unplaced,
    Location(LocationId),
}

/// Contagem de uma parte da coleção.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Totals {
    /// Cópias reais. Proxy não entra.
    pub copies: u64,
    pub proxies: u64,
    /// Cartas distintas com ao menos uma cópia real, em qualquer impressão.
    pub cards: u64,
    /// Linhas sem edição, reais ou proxies.
    pub pending: u64,
}

/// Um local, como uma caixa ou um fichário.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    pub id: LocationId,
    pub name: String,
    /// Impressão escolhida como capa.
    pub cover: Option<String>,
    /// Impressão de maior custo do local, para quando não há capa escolhida.
    pub priciest: Option<String>,
    pub totals: Totals,
}

/// Os locais e as contagens, sem as linhas.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shelves {
    /// Na ordem do usuário.
    pub locations: Vec<Location>,
    /// O que está sem local.
    pub unplaced: Totals,
    /// A coleção inteira, sem as cartas dos decks. `cards` não é a soma dos locais: a
    /// mesma carta pode estar em vários.
    pub all: Totals,
    /// A impressão de maior custo do que está sem local, para a capa.
    pub unplaced_priciest: Option<String>,
    /// E a da coleção inteira.
    pub all_priciest: Option<String>,
}

/// Uma linha da coleção.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CollectionCard {
    pub id: CollectionCardId,
    pub location: Option<LocationId>,
    /// O nome gravado. O que a tela mostra é o de [`Self::shown_name`].
    pub name: String,
    pub quantity: u32,
    pub finish: CardFinish,
    pub condition: CardCondition,
    pub proxy: bool,
    pub for_trade: bool,
    pub oracle_id: Option<String>,
    /// `None` na carta sem edição, que só tem nome.
    pub printing_id: Option<String>,
    /// `None` na carta sem edição e enquanto os dados não chegaram do Scryfall.
    pub printing: Option<Printing>,
    /// Quando entrou, em milissegundos desde 1970, pelo relógio do aparelho.
    pub added_at: i64,
    /// Na ordem em que foram postas.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<TagKey>,
}

impl CollectionCard {
    /// O nome a mostrar: o da carta, como na busca, que é o impresso em português ou o de sabor. O gravado
    /// vale se não é o em inglês da ficha, ou enquanto ela não chega.
    pub fn shown_name(&self) -> &str {
        let sheet = self.printing.as_ref();
        let sheet = sheet.filter(|sheet| matches!(&*sheet.lang, "en" | "pt"));
        let printed = sheet.and_then(|sheet| sheet.printed_name.as_ref().zip(Some(&sheet.name)));
        match printed {
            Some((printed, english)) if is_same_name(&self.name, english) => printed,
            _ => &self.name,
        }
    }

    /// O nome gravado é um dos que a ficha da impressão traz? Então não é da pessoa.
    pub fn is_named_by_sheet(&self) -> bool {
        self.printing.as_ref().is_some_and(|sheet| {
            let mut names = std::iter::once(&sheet.name).chain(&sheet.printed_name);
            names.any(|name| is_same_name(&self.name, name))
        })
    }
}

/// Os iguais letra a letra, que são quase todos, não pagam a conta.
fn is_same_name(one: &str, other: &str) -> bool {
    one == other || normalize_name(one) == normalize_name(other)
}

/// As linhas de um lugar, todas de uma leitura só.
#[derive(Debug, Clone, PartialEq)]
pub struct CollectionRead {
    pub cards: Vec<CollectionCard>,
    /// Alguma linha da coleção, ou a ficha de uma, mudou enquanto a resposta vinha. A tela
    /// lê de novo.
    pub is_outdated: bool,
}

/// Uma parte de um [`CollectionRead`], como o banco a manda.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CollectionPart {
    pub cards: Vec<CollectionCard>,
    /// O banco guarda o resto.
    pub has_more: bool,
    /// Só a última parte sabe.
    pub is_outdated: bool,
}

/// Carta a gravar na coleção.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewCollectionCard {
    pub name: String,
    pub location: Option<LocationId>,
    pub quantity: u32,
    pub finish: CardFinish,
    pub condition: CardCondition,
    pub proxy: bool,
    pub for_trade: bool,
    /// `None` grava a carta sem edição.
    pub printing: Option<Printing>,
}

/// Identifica uma importação, de lista ou de backup, para a repetida não somar de novo. A tela cria um
/// uuid quando o usuário confirma a lista e o mantém ao tentar outra vez.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportId(pub String);

/// O que aconteceu com uma linha da lista importada.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImportedLine {
    /// Entrou, somada a esta linha da coleção.
    Added(CollectionCardId),
    /// Ficou de fora, por este motivo.
    Refused(Cow<'static, str>),
}

/// O resultado de uma importação.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Imported {
    /// Uma para cada linha da lista, na mesma ordem.
    pub lines: Vec<ImportedLine>,
    /// Esta importação já tinha entrado antes, e nada foi somado agora. `lines` é o
    /// resultado daquela vez.
    pub is_repeated: bool,
    /// `undo` desfaz a importação inteira. `None` se nada entrou ou se ela passa do que o banco
    /// lembra. Na repetida, é o da primeira vez, ou `None` se já não se pode desfazer.
    pub written: CollectionWritten,
}

/// Parte das cópias de uma linha.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SomeCopies {
    pub card: CollectionCardId,
    pub quantity: u32,
}

/// Mudança numa linha. `None` mantém o que ela tem.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CollectionEdit {
    pub card: CollectionCardId,
    pub printing: Option<Printing>,
    pub name: Option<String>,
    pub finish: Option<CardFinish>,
    pub condition: Option<CardCondition>,
}

/// Mudança em parte das cópias de uma linha. `None` mantém o que ela tem.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CopiesEdit {
    pub copies: SomeCopies,
    pub printing: Option<Printing>,
    pub finish: Option<CardFinish>,
    pub condition: Option<CardCondition>,
    pub proxy: Option<bool>,
    pub for_trade: Option<bool>,
    pub tags: TagEdit,
}

/// O que uma gravação mudou, para a tela não reler o resto.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CollectionWritten {
    /// Linhas novas ou alteradas, já como ficaram. Inclui as que só ganharam dados
    /// novos da impressão.
    pub changed: Vec<CollectionCard>,
    /// Linhas que saíram, inclusive as que se juntaram a outra.
    pub removed: Vec<CollectionCardId>,
    /// Todas as contagens, já novas.
    pub shelves: Shelves,
    /// Como desfazer. `None` na gravação que não se desfaz: excluir um local, esvaziar,
    /// importar e o próprio desfazer. A linha que só ganhou a ficha não está nele.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo: Option<CollectionUndo>,
}

/// Uma carta, em qualquer impressão. Sem `oracle_id`, é achada pelo nome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardRef {
    pub name: String,
    pub oracle_id: Option<String>,
}

/// Cópias a retirar da coleção.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Withdrawal {
    pub card: CardRef,
    /// Só desta impressão. `None` aceita qualquer uma.
    pub printing_id: Option<String>,
    pub quantity: u32,
}

/// Cópias que saíram de uma linha.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Taken {
    /// A linha como era antes. Tem o que é preciso para desfazer.
    pub card: CollectionCard,
    pub quantity: u32,
}

/// O que se achou para um pedido de retirada.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WithdrawnLine {
    pub taken: Vec<Taken>,
    /// Quantas cópias faltaram.
    pub missing: u32,
}

/// O resultado de uma retirada.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Withdrawn {
    /// Uma para cada pedido, na mesma ordem.
    pub lines: Vec<WithdrawnLine>,
    pub written: CollectionWritten,
}

/// Cópias de uma carta numa zona de um deck.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InDeck {
    pub deck: DeckId,
    pub deck_name: String,
    pub is_virtual: bool,
    pub zone: CardZone,
    pub proxy: bool,
    pub quantity: u64,
}

/// Cópias de uma carta num local.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InLocation {
    pub location: Option<LocationId>,
    pub proxy: bool,
    pub quantity: u64,
}

/// Onde está uma carta, em qualquer impressão.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardUse {
    pub card: CardRef,
    /// Uma impressão da carta, para a imagem.
    pub printing_id: Option<String>,
    pub decks: Vec<InDeck>,
    pub locations: Vec<InLocation>,
    /// Usada em múltiplos decks: quantas cópias reais o usuário diz ter para todos
    /// eles, no lugar da soma dos decks.
    pub shared: Option<u32>,
}

impl CardUse {
    /// Cópias reais na coleção.
    pub fn in_collection(&self) -> u64 {
        let real = self.locations.iter().filter(|copies| !copies.proxy);
        real.map(|copies| copies.quantity).sum()
    }

    /// Cópias reais que os decks físicos usam. O maybeboard não conta.
    pub fn used(&self) -> u64 {
        self.in_decks(|copies| !copies.proxy && !copies.is_virtual)
    }

    /// Cópias que os decks virtuais pedem. Pedir não reserva: elas ficam livres para
    /// os decks físicos.
    pub fn requested(&self) -> u64 {
        self.in_decks(|copies| !copies.proxy && copies.is_virtual)
    }

    /// Proxies em qualquer deck.
    pub fn proxies(&self) -> u64 {
        self.in_decks(|copies| copies.proxy)
    }

    fn in_decks(&self, wanted: impl Fn(&InDeck) -> bool) -> u64 {
        let counted = self.decks.iter().filter(|c| c.zone != CardZone::Maybe);
        counted
            .filter(|copies| wanted(copies))
            .map(|copies| copies.quantity)
            .sum()
    }

    /// Cópias reais que o usuário tem: as da coleção e as que estão nos decks
    /// físicos.
    pub fn owned(&self) -> u64 {
        self.in_collection() + self.shared.map_or_else(|| self.used(), u64::from)
    }

    /// Cópias que faltam: as proxies dos decks e o que os decks usam ou pedem além
    /// do que existe.
    pub fn missing(&self) -> u64 {
        self.proxies() + (self.used() + self.requested()).saturating_sub(self.owned())
    }
}

/// Uma carta que está em algum deck, em qualquer impressão, com as linhas da coleção que são
/// dela.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CardInDecks {
    pub card: CardRef,
    /// Uma impressão da carta, para a imagem, e os dados dela, se o aparelho os tem.
    pub printing_id: Option<String>,
    pub printing: Option<Printing>,
    /// Físicos e virtuais, com a zona. O maybeboard também vem, e não usa a carta.
    pub decks: Vec<InDeck>,
    /// Como em [`CardUse::shared`].
    pub shared: Option<u32>,
    pub lines: Vec<CollectionCardId>,
    /// Podem ser dela: a linha, da coleção ou do deck, só tem nome, e ele serve a mais de uma
    /// carta.
    pub doubtful: Vec<CollectionCardId>,
}

/// O que está nos decks físicos, fora do maybeboard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DeckTotals {
    /// Cópias reais. A carta usada em múltiplos decks conta uma vez, com a quantidade que o
    /// usuário informou.
    pub copies: u64,
    pub proxies: u64,
    /// Cartas distintas com ao menos uma cópia real.
    pub cards: u64,
}

/// O total da seção dos decks, que fica à parte do da coleção.
pub fn deck_totals(cards: &[CardInDecks]) -> DeckTotals {
    let mut totals = DeckTotals::default();
    for card in cards {
        let is_counted = |uses: &&InDeck| !uses.is_virtual && uses.zone != CardZone::Maybe;
        let (mut copies, mut proxies) = (0, 0);
        for uses in card.decks.iter().filter(is_counted) {
            *(if uses.proxy {
                &mut proxies
            } else {
                &mut copies
            }) += uses.quantity;
        }
        if copies > 0 {
            totals.cards += 1;
            totals.copies += card.shared.map_or(copies, u64::from);
        }
        totals.proxies += proxies;
    }
    totals
}

/// Uma linha de CSV pronta para gravar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CsvCard {
    pub card: NewCollectionCard,
    /// A impressão que o arquivo diz, quando `card.printing` está vazia. A carta entra com ela,
    /// e os dados chegam depois, com `CardSearch::fetch_missing`.
    pub printing_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CsvAnswer {
    Done(Imported),
    /// Nada foi gravado.
    Ask(CsvQuestion),
}

/// A coleção já tem cartas. Se forem as do arquivo, ela dobraria.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CsvQuestion {
    /// O que há no arquivo.
    pub new: ImportTotals,
    /// Quanto dele já está na coleção, em qualquer local e com ou sem a marca de troca. É a mesma
    /// carta se são iguais a impressão, ou o nome se não há uma, o acabamento, a condição e o proxy.
    pub is_here: ImportOverlap,
    /// Vai de volta em `import_csv` se o usuário confirmar.
    pub confirmation: ImportConfirmation,
}

/// Quantas cópias reais da carta de uma linha do deck a coleção tem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeckCardCopies {
    pub card: DeckCardId,
    pub copies: u64,
}

/// Coleção guardada no aparelho.
///
/// Cada gravação é uma transação: ou entra inteira, ou nada muda. Um id que não
/// existe mais desfaz a chamada toda, com `StoreError::NotFound`.
pub trait CollectionStore {
    /// Os locais e todas as contagens.
    fn shelves(&self) -> Reply<Shelves>;
    /// O local novo entra no fim. Nome que já existe devolve o local que o tem.
    fn create_location(&self, name: String) -> Reply<Location>;
    /// Nome de outro local é recusado, com `StoreError::NameTaken`.
    fn rename_location(&self, location: LocationId, name: String) -> Reply<Location>;
    /// Id da impressão da capa. `None` volta à automática.
    fn set_location_cover(&self, location: LocationId, printing: Option<String>)
    -> Reply<Location>;
    /// Os locais citados vão para o começo, nesta ordem.
    fn reorder_locations(&self, locations: Vec<LocationId>) -> Reply<()>;
    /// As cartas do local ficam sem local.
    fn delete_location(&self, location: LocationId) -> Reply<CollectionWritten>;

    /// Na ordem em que entraram. A tela ordena com `card_sort`.
    /// Desistir da resposta larga o que falta chegar.
    fn cards(&self, place: Place) -> Reply<CollectionRead>;
    /// As cartas sem edição, de todos os locais.
    fn pending(&self) -> Reply<Vec<CollectionCard>>;
    /// Soma na linha idêntica, se houver. Nunca mexe em outra linha.
    fn add_card(&self, card: NewCollectionCard) -> Reply<CollectionWritten>;
    /// Zero remove a linha.
    fn set_quantity(&self, card: CollectionCardId, quantity: u32) -> Reply<CollectionWritten>;
    fn remove_cards(&self, cards: Vec<CollectionCardId>) -> Reply<CollectionWritten>;
    fn clear(&self, place: Place) -> Reply<CollectionWritten>;
    /// Move linhas inteiras. Como nas quatro seguintes, as que ficarem idênticas se
    /// juntam, e só elas.
    fn move_cards(
        &self,
        cards: Vec<CollectionCardId>,
        location: Option<LocationId>,
    ) -> Reply<CollectionWritten>;
    /// Move só estas cópias. O resto da linha fica onde está. Mais cópias do que a
    /// linha tem é `StoreError::Invalid`.
    fn move_copies(
        &self,
        copies: Vec<SomeCopies>,
        location: Option<LocationId>,
    ) -> Reply<CollectionWritten>;
    fn set_proxy(&self, cards: Vec<CollectionCardId>, proxy: bool) -> Reply<CollectionWritten>;
    /// Põe e tira etiquetas de cada linha. A que não existe mais, para pôr, é `NotFound`.
    fn tag_cards(&self, cards: Vec<CollectionCardId>, edit: TagEdit) -> Reply<CollectionWritten>;
    fn edit_cards(&self, edits: Vec<CollectionEdit>) -> Reply<CollectionWritten>;
    fn set_for_trade(
        &self,
        cards: Vec<CollectionCardId>,
        for_trade: bool,
    ) -> Reply<CollectionWritten>;
    /// Muda só estas cópias, e o resto da linha fica como está. Elas vão para outra linha, ou
    /// para a igual que já houver: nessa, a etiqueta posta entra, e a tirada fica. Só etiqueta
    /// em parte das cópias é `StoreError::Invalid`: a linha não se divide por elas.
    fn edit_copies(&self, edit: CopiesEdit) -> Reply<CollectionWritten>;
    /// Volta as linhas ao que eram. Se alguma já não está como a gravação a deixou, ou se o
    /// banco não lembra a gravação, é `StoreError::CannotUndo` e nada muda. A linha pode voltar
    /// com outro id: vale o que vem na resposta. Cada gravação só se desfaz uma vez.
    fn restore(&self, undo: CollectionUndo) -> Reply<CollectionWritten>;
}

/// Listas e arquivos que entram na coleção guardada no aparelho.
///
/// À parte de [`CollectionStore`] para a tela que só vê e muda não levar estes pedidos. Vale a
/// mesma regra: cada gravação é uma transação.
pub trait CollectionImport {
    /// Soma a lista à coleção, numa gravação só. Linha que não serve fica de fora e
    /// é apontada no resultado, sem impedir as outras.
    fn import(&self, import: ImportId, cards: Vec<NewCollectionCard>) -> Reply<Imported>;
    /// O mesmo, para um arquivo de coleção. Se a coleção já tem cartas, só grava com a
    /// confirmação que vem na pergunta, e com o mesmo `import`.
    fn import_csv(
        &self,
        import: ImportId,
        cards: Vec<CsvCard>,
        confirmation: Option<ImportConfirmation>,
    ) -> Reply<CsvAnswer>;
}

/// O cruzamento da coleção com os decks.
///
/// À parte de [`CollectionStore`] pelo mesmo motivo de [`CollectionImport`], e com a mesma regra.
pub trait CollectionUse {
    /// Retira cópias reais. Com `proxies`, também as proxies, depois das reais.
    fn withdraw(&self, cards: Vec<Withdrawal>, from: Place, proxies: bool) -> Reply<Withdrawn>;

    /// Onde está cada carta pedida, na mesma ordem.
    fn find_cards(&self, cards: Vec<CardRef>) -> Reply<Vec<CardUse>>;
    /// Uma para cada linha do deck.
    fn deck_copies(&self, deck: DeckId) -> Reply<Vec<DeckCardCopies>>;
    /// Todas as cartas dos decks, menos terreno básico. Carta que só está em
    /// maybeboard aparece, com uso zero.
    fn usage(&self) -> Reply<Vec<CardUse>>;
    /// Todas as cartas dos decks, com terreno básico, e as linhas da coleção de cada uma.
    /// Linha que não aparece em nenhuma não está em deck.
    fn in_decks(&self) -> Reply<Vec<CardInDecks>>;
    /// Marca a carta como usada em múltiplos decks, com a quantidade real. `None`
    /// desmarca.
    fn set_shared(&self, card: CardRef, copies: Option<u32>) -> Reply<CardUse>;
}

#[cfg(test)]
mod tests {
    use super::{CollectionCard, CollectionCardId};
    use crate::csv::{CardCondition, CardFinish};
    use crate::decks::Printing;

    /// A linha com este nome gravado, e a ficha: o idioma, o nome em inglês e o impresso.
    fn card(name: &str, sheet: Option<(&str, &str, Option<&str>)>) -> CollectionCard {
        CollectionCard {
            id: CollectionCardId("um".to_owned()),
            location: None,
            name: name.to_owned(),
            quantity: 1,
            finish: CardFinish::Nonfoil,
            condition: CardCondition::NearMint,
            proxy: false,
            for_trade: false,
            oracle_id: None,
            printing_id: Some("a".to_owned()),
            printing: sheet.map(|(lang, english, printed)| Printing {
                id: "a".to_owned(),
                oracle_id: "o".to_owned(),
                set_code: "s".to_owned(),
                collector_number: "1".to_owned(),
                lang: lang.to_owned(),
                name: english.to_owned(),
                printed_name: printed.map(str::to_owned),
                type_line: String::new(),
                oracle_text: String::new(),
                mana_cost: String::new(),
                mana_value: 0.0,
                colors: Vec::new(),
                color_identity: Vec::new(),
                layout: "normal".to_owned(),
                has_back: false,
            }),
            added_at: 0,
            tags: Vec::new(),
        }
    }

    #[test]
    fn the_name_on_the_card() {
        let opt = Some(("pt", "Opt", Some("Optar")));
        let fire = Some(("pt", "Fire // Ice", Some("Fogo // Gelo")));
        let golbez = "Golbez, Clad In Darkness";
        let konrad = Some(("en", "Syr Konrad, the Grim", Some(golbez)));
        for (name, sheet, shown, is_of_sheet) in [
            ("Opt", opt, "Optar", true),
            ("  OPT ", opt, "Optar", true),
            ("Optar", opt, "Optar", true),
            ("Minha Opt", opt, "Minha Opt", false),
            // As duas faces, e uma só: a linha não diz a carta inteira.
            ("Fire // Ice", fire, "Fogo // Gelo", true),
            ("Fire", fire, "Fire", false),
            // O nome de sabor.
            ("Syr Konrad, the Grim", konrad, golbez, true),
            // Outro idioma aparece em inglês, como na busca.
            ("Opt", Some(("ja", "Opt", Some("選択"))), "Opt", true),
            ("Opt", Some(("en", "Opt", None)), "Opt", true),
            ("Opt", None, "Opt", false),
        ] {
            let card = card(name, sheet);
            assert_eq!(card.shown_name(), shown, "{name} {sheet:?}");
            assert_eq!(card.is_named_by_sheet(), is_of_sheet, "{name} {sheet:?}");
        }
    }
}
