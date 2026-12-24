//! A leitura da conta contra um servidor de mentira, com linhas inventadas.
#![cfg(not(target_arch = "wasm32"))]
#![expect(clippy::unwrap_used, clippy::panic, reason = "teste")]

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use grimorio_core::account::{AccountAnswer, AccountContent, AccountPart, AccountStore};
use grimorio_core::import::{ImportChoice, ImportConfirmation};
use grimorio_core::storage::Reply;
use grimorio_supabase::{
    Config, Error, Pending, Request, Response, Secret, SessionStorage, Supabase, Transport,
    Unanswered,
};
use grimorio_sync::{Account, DownloadError, download, hand_over};
use serde_json::{Value, json};

type Change = Box<dyn Fn(&Server, u32)>;

/// Responde às páginas como o servidor de verdade: filtra, ordena, conta e corta.
struct Server {
    tables: RefCell<BTreeMap<&'static str, Vec<Value>>>,
    /// Quantas linhas ele aceita mandar de uma vez.
    most: Cell<usize>,
    asked: RefCell<Vec<String>>,
    /// Chamado antes de cada leitura, com o número dela.
    change: RefCell<Option<Change>>,
    /// Muda a contagem da resposta de número tal.
    count: Cell<Option<(u32, i64)>>,
    fails_at: Cell<Option<u32>>,
    stored: RefCell<Option<String>>,
}

const TABLES: [&str; 6] = [
    "decks",
    "deck_cards",
    "locations",
    "collection",
    "custom_tags",
    "multi_deck",
];

impl Server {
    fn read(&self, url: &str) -> Response {
        let url = url
            .strip_prefix("https://exemplo.invalid/rest/v1/")
            .unwrap();
        let (table, query) = url.split_once('?').unwrap();
        self.asked.borrow_mut().push(url.to_owned());
        let turn = u32::try_from(self.asked.borrow().len()).unwrap();
        if let Some(change) = &*self.change.borrow() {
            change(self, turn);
        }
        if self.fails_at.get() == Some(turn) {
            return Response {
                status: 403,
                content_range: None,
                body: Vec::new(),
            };
        }
        let query: Vec<(&str, &str)> = query
            .split('&')
            .map(|p| p.split_once('=').unwrap())
            .collect();
        let get = |name: &str| {
            query
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| *value)
        };
        let key = get("order").unwrap().strip_suffix(".asc").unwrap();
        let order = |row: &Value| (row[key].as_i64(), row[key].as_str().map(str::to_owned));
        let after = get(key).map(|filter| {
            let value = filter.strip_prefix("gt.").unwrap().replace("%20", " ");
            value
                .parse()
                .map_or((None, Some(value)), |id: i64| (Some(id), None))
        });
        let mut rows = self.tables.borrow()[table].clone();
        rows.sort_by_key(order);
        rows.retain(|row| after.as_ref().is_none_or(|after| order(row) > *after));
        let mut total = i64::try_from(rows.len()).unwrap();
        if let Some((at, more)) = self.count.get().filter(|(at, _)| *at == turn) {
            assert_eq!(at, turn);
            total += more;
        }
        let limit: usize = get("limit").unwrap().parse().unwrap();
        rows.truncate(limit.min(self.most.get()));
        let columns: Vec<&str> = get("select").unwrap().split(',').collect();
        for row in &mut rows {
            let row = row.as_object_mut().unwrap();
            for column in &columns {
                assert!(row.contains_key(*column), "{table} não tem {column}");
            }
            row.retain(|name, _| columns.contains(&name.as_str()));
        }
        Response {
            status: 200,
            content_range: Some(format!("0-0/{total}")),
            body: serde_json::to_vec(&rows).unwrap(),
        }
    }
}

struct Device(Rc<Server>);

impl Transport for Device {
    fn send(&self, request: Request) -> Pending<Result<Response, Unanswered>> {
        let answer = if request.url.contains("/auth/v1/token") {
            let session = json!({
                "access_token": "acesso", "refresh_token": "renova", "expires_in": 3600,
                "user": { "id": "ana" },
            });
            Response {
                status: 200,
                content_range: None,
                body: session.to_string().into_bytes(),
            }
        } else {
            self.0.read(&request.url)
        };
        Box::pin(async { Ok(answer) })
    }

    fn wait(&self, _: Duration) -> Pending<()> {
        Box::pin(async {})
    }

    fn now(&self) -> Duration {
        Duration::from_hours(500_000)
    }
}

impl SessionStorage for Device {
    fn get(&self) -> Option<String> {
        self.0.stored.borrow().clone()
    }

    fn set(&self, text: &str) -> bool {
        self.0.stored.replace(Some(text.to_owned()));
        true
    }

    fn remove(&self) {
        self.0.stored.take();
    }
}

fn run<T>(work: impl Future<Output = T>) -> T {
    let mut work = pin!(work);
    match work.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(done) => done,
        Poll::Pending => panic!("ficou esperando"),
    }
}

fn deck(id: i64) -> Value {
    json!({
        "id": id, "user_id": "ana", "name": format!("Deck {id}"), "format": "commander",
        "notes": "Anotação", "created_at": 1_700_000_000_000_i64, "cover_uri": null,
        "virtual": 1, "sort_order": 2,
    })
}

fn card(id: i64, deck: i64) -> Value {
    json!({
        "id": id, "user_id": "ana", "deck_id": deck, "name": "Optar", "english_name": "Opt",
        "scryfall_id": "imp", "quantity": 3, "sideboard": 0, "set_code": "dom",
        "collector_number": "60", "zone": "side", "tags": "[\"compra\"]", "tags_src": "manual",
        "added_at": 5, "proxy": 1,
        // Não se pede.
        "image_uri": "x", "mana_value": 1.0,
    })
}

fn owned(id: i64, location: Option<i64>) -> Value {
    json!({
        "id": id, "user_id": "ana", "name": "Optar", "english_name": "Opt", "scryfall_id": "imp",
        "quantity": 4, "set_code": "dom", "collector_number": "60", "finish": "foil",
        "condition": "SP", "edition_status": "defined", "location": "Caixa",
        "location_id": location, "proxy": 0, "tags": null, "tags_src": null, "for_trade": 1,
        "added_at": 6, "match_key": "opt",
    })
}

fn location(id: i64) -> Value {
    json!({
        "id": id, "user_id": "ana", "name": "Pasta", "created_at": 1, "cover_uri": "capa",
        "sort_order": null,
    })
}

fn shared(key: &str) -> Value {
    json!({ "user_id": "ana", "match_key": key, "real_qty": 2 })
}

impl Server {
    fn empty() -> Rc<Self> {
        Rc::new(Self {
            tables: RefCell::new(TABLES.map(|table| (table, Vec::new())).into()),
            most: Cell::new(1000),
            asked: RefCell::default(),
            change: RefCell::default(),
            count: Cell::default(),
            fails_at: Cell::default(),
            stored: RefCell::default(),
        })
    }

    fn new() -> Rc<Self> {
        let server = Self::empty();
        let tag =
            json!({ "id": 8, "user_id": "ana", "key": "k", "label": "Compra", "color": "#fff" });
        server.put("decks", [deck(1), deck(2)]);
        server.put("deck_cards", [card(10, 1), card(11, 2), card(12, 2)]);
        server.put("locations", [location(5)]);
        server.put("collection", [owned(20, Some(5)), owned(21, None)]);
        server.put("custom_tags", [tag]);
        server.put(
            "multi_deck",
            [shared("sol ring"), shared("arcane signet"), shared("opt")],
        );
        server
    }

    fn put(&self, table: &'static str, rows: impl IntoIterator<Item = Value>) {
        self.tables
            .borrow_mut()
            .entry(table)
            .or_default()
            .extend(rows);
    }

    fn supabase(self: &Rc<Self>) -> Supabase {
        self.stored.take();
        let config = Config::new(
            Some("https://exemplo.invalid"),
            Some("sb_publishable_inventada"),
        );
        let device = Rc::new(Device(self.clone()));
        let supabase = Supabase::new(config.unwrap(), device.clone(), device);
        run(supabase.sign_in("ana", &Secret::new("senha"))).unwrap();
        supabase
    }

    fn download(self: &Rc<Self>) -> Result<Account, DownloadError> {
        run(download(&self.supabase()))
    }
}

#[test]
fn every_used_column_arrives() {
    let account = Server::new().download().unwrap();
    assert_eq!(account.user.id, "ana");
    let deck = &account.rows.decks[1];
    assert_eq!(deck.id, Some(2));
    assert_eq!(deck.name.as_deref(), Some("Deck 2"));
    assert_eq!(deck.format.as_deref(), Some("commander"));
    assert_eq!(deck.notes.as_deref(), Some("Anotação"));
    assert_eq!((deck.is_virtual, deck.order), (Some(1), Some(2)));
    assert_eq!(
        (deck.created_at, &deck.cover),
        (Some(1_700_000_000_000), &None)
    );

    let card = &account.rows.cards[1];
    assert_eq!(
        (card.id, card.deck, card.sideboard),
        (Some(11), Some(2), Some(0))
    );
    assert_eq!(card.zone.as_deref(), Some("side"));
    let line = &card.line;
    assert_eq!(
        (line.name.as_deref(), line.english.as_deref()),
        (Some("Optar"), Some("Opt"))
    );
    assert_eq!(
        (line.printing.as_deref(), line.set_code.as_deref()),
        (Some("imp"), Some("dom"))
    );
    assert_eq!(
        (line.number.as_deref(), line.quantity),
        (Some("60"), Some(3))
    );
    assert_eq!((line.proxy, line.added_at), (Some(1), Some(5)));
    assert_eq!(line.tags.as_deref(), Some("[\"compra\"]"));
    assert_eq!(line.tags_from.as_deref(), Some("manual"));

    let owned = &account.rows.collection[0];
    assert_eq!(
        (owned.id, owned.location, owned.for_trade),
        (Some(20), Some(5), Some(1))
    );
    assert_eq!(
        (owned.finish.as_deref(), owned.condition.as_deref()),
        (Some("foil"), Some("SP"))
    );
    assert_eq!(owned.edition.as_deref(), Some("defined"));
    assert_eq!(owned.location_name.as_deref(), Some("Caixa"));
    let line = &owned.line;
    assert_eq!(
        (line.name.as_deref(), line.english.as_deref()),
        (Some("Optar"), Some("Opt"))
    );
    assert_eq!(
        (line.printing.as_deref(), line.set_code.as_deref()),
        (Some("imp"), Some("dom"))
    );
    assert_eq!(
        (line.number.as_deref(), line.quantity),
        (Some("60"), Some(4))
    );
    assert_eq!(
        (line.proxy, line.added_at, &line.tags),
        (Some(0), Some(6), &None)
    );

    let place = &account.rows.locations[0];
    assert_eq!((place.id, place.name.as_deref()), (Some(5), Some("Pasta")));
    assert_eq!(
        (place.cover.as_deref(), place.created_at),
        (Some("capa"), Some(1))
    );
    let tag = &account.rows.tags[0];
    assert_eq!(
        (tag.key.as_deref(), tag.label.as_deref()),
        (Some("k"), Some("Compra"))
    );
    assert_eq!(tag.color.as_deref(), Some("#fff"));
    assert_eq!(account.rows.shared[0].key.as_deref(), Some("arcane signet"));
    assert_eq!(account.rows.shared[0].quantity, Some(2));
}

#[test]
fn a_server_that_cuts_pages_gives_everything() {
    let server = Server::new();
    server.most.set(1);
    let account = server.download().unwrap();
    assert_eq!((account.rows.decks.len(), account.rows.cards.len()), (2, 3));
    assert_eq!(
        (account.rows.collection.len(), account.rows.shared.len()),
        (2, 3)
    );

    server.put("collection", (100..2600).map(|id| owned(id, None)));
    for most in [1000, 700] {
        server.most.set(most);
        assert_eq!(server.download().unwrap().rows.collection.len(), 2502);
    }
    // Pede sempre dali em diante.
    let asked = server.asked.borrow();
    let last = asked.iter().rfind(|url| url.starts_with("collection"));
    assert!(
        last.unwrap()
            .contains("&id=gt.2197&order=id.asc&limit=1000")
    );
    // A chave de texto vai inteira.
    let is_text = |url: &String| url.contains("&match_key=gt.arcane%20signet&order=match_key.asc");
    assert!(asked.iter().any(is_text));
}

#[test]
fn lines_that_come_and_go_during_the_read() {
    let server = Server::empty();
    server.put("collection", (1..=6).map(|id| owned(id, None)));
    server.most.set(2);
    // Antes da quinta leitura, a segunda página da coleção: sai uma já lida e uma por ler, e
    // entra uma no fim.
    server.change.replace(Some(Box::new(|server, turn| {
        if turn == 5 {
            let mut tables = server.tables.borrow_mut();
            let rows = tables.get_mut("collection").unwrap();
            rows.retain(|row| row["id"] != 1 && row["id"] != 4);
            rows.push(owned(7, None));
        }
    })));
    let account = server.download().unwrap();
    let ids: Vec<i64> = account
        .rows
        .collection
        .iter()
        .filter_map(|row| row.id)
        .collect();
    assert_eq!(ids, [1, 2, 3, 5, 6, 7]);
}

#[test]
fn a_count_that_does_not_close_gives_nothing() {
    // Uma leitura por tabela, na ordem em que são pedidas.
    let order = TABLES;
    for (turn, table) in (1..).zip(order) {
        // Diz que há mais, e a página seguinte vem vazia dizendo o mesmo; ou diz menos do que
        // mandou.
        let server = Server::new();
        server.count.set(Some((turn, -1)));
        assert_eq!(
            server.download().unwrap_err(),
            DownloadError::Incomplete(table)
        );
    }
    let server = Server::empty();
    server.count.set(Some((1, 3)));
    assert_eq!(
        server.download().unwrap_err(),
        DownloadError::Incomplete("decks")
    );
    // A mesma linha duas vezes.
    let server = Server::new();
    server.put("decks", [deck(2)]);
    assert_eq!(
        server.download().unwrap_err(),
        DownloadError::Incomplete("decks")
    );
}

/// Pela contagem, antes de ler o que passa.
#[test]
fn an_account_beyond_the_limits_is_refused() {
    // Duas, uma e uma linhas nestas tabelas.
    for (turn, table, there) in [(1, "decks", 2), (3, "locations", 1), (5, "custom_tags", 1)] {
        for (total, is_refused) in [(5_000, false), (5_001, true)] {
            let server = Server::new();
            server.count.set(Some((turn, total - there)));
            let error = server.download().err();
            assert_eq!(error, is_refused.then_some(DownloadError::TooMany(table)));
        }
    }
    // A soma: já vieram 2 decks, 3 cartas e 1 local.
    for (total, is_refused) in [(499_994, false), (499_995, true)] {
        let server = Server::new();
        server.count.set(Some((4, total - 2)));
        let error = server.download().err();
        let expected = is_refused.then_some(DownloadError::TooMany("collection"));
        assert_eq!(error, expected);
        assert_eq!(server.asked.borrow().len(), if is_refused { 4 } else { 7 });
    }
}

#[test]
fn a_failure_in_any_table_gives_nothing() {
    for turn in 1..=6 {
        let server = Server::new();
        server.fails_at.set(Some(turn));
        let refused = Error::Refused {
            status: 403,
            code: None,
        };
        assert_eq!(
            server.download().unwrap_err(),
            DownloadError::Supabase(refused)
        );
    }
}

#[test]
fn a_line_of_someone_else_refuses_everything() {
    for table in TABLES {
        let server = Server::new();
        server.tables.borrow_mut().get_mut(table).unwrap()[0]["user_id"] = json!("bia");
        assert_eq!(
            server.download().unwrap_err(),
            DownloadError::NotYours(table)
        );
    }
}

#[test]
fn leaving_or_changing_the_user_stops_the_read() {
    let server = Server::empty();
    server.change.replace(Some(Box::new(|server, turn| {
        if turn == 3 {
            server.stored.take();
        }
    })));
    let error = server.download().unwrap_err();
    assert_eq!(error, DownloadError::Supabase(Error::SignedOut));

    // As tabelas da outra pessoa vazias passariam por falta de cartas.
    let server = Server::empty();
    server.change.replace(Some(Box::new(|server, turn| {
        if turn == 3 {
            let text = server.stored.take().unwrap();
            server
                .stored
                .replace(Some(text.replace("\"ana\"", "\"bia\"")));
        }
    })));
    let error = server.download().unwrap_err();
    assert_eq!(error, DownloadError::Supabase(Error::OtherUser));

    let supabase = server.supabase();
    server.stored.take();
    let error = run(download(&supabase)).unwrap_err();
    assert_eq!(error, DownloadError::Supabase(Error::SignedOut));
}

#[test]
fn a_child_without_its_parent_reads_again() {
    // Um deck criado, com a carta, depois de os decks serem lidos.
    let server = Server::new();
    server.change.replace(Some(Box::new(|server, turn| {
        if turn == 2 {
            server.put("decks", [deck(3)]);
            server.put("deck_cards", [card(13, 3)]);
        }
    })));
    let account = server.download().unwrap();
    assert_eq!((account.rows.decks.len(), account.rows.cards.len()), (3, 4));
    assert_eq!(server.asked.borrow().len(), 12);

    // Um local que nunca aparece: lê só mais uma vez, e a linha vai como está.
    let server = Server::new();
    server.put("collection", [owned(22, Some(99))]);
    let account = server.download().unwrap();
    assert_eq!(account.rows.collection[2].location, Some(99));
    assert_eq!(server.asked.borrow().len(), 12);
}

#[test]
fn an_empty_account_and_a_value_of_another_kind() {
    let account = Server::empty().download().unwrap();
    assert!(account.rows.decks.is_empty() && account.rows.collection.is_empty());

    let server = Server::new();
    server.tables.borrow_mut().get_mut("deck_cards").unwrap()[0]["quantity"] = json!("três");
    let error = server.download().unwrap_err();
    assert_eq!(
        error,
        DownloadError::Supabase(Error::Unreadable("as linhas"))
    );
}

#[test]
fn the_account_does_not_show_its_data() {
    let account = Server::new().download().unwrap();
    let shown = format!("{account:?}");
    for hidden in ["Deck", "Optar", "ana", "Anota"] {
        assert!(
            !shown.replace("Account", "").contains(hidden),
            "{hidden}: {shown}"
        );
    }
    let error = DownloadError::NotYours("decks");
    assert_eq!(error.to_string(), "decks trouxe dados de outro usuário");
}

/// Anota o que chega ao banco.
#[derive(Default)]
struct Bank(RefCell<Vec<(&'static str, usize)>>);

impl AccountStore for Bank {
    fn begin(&self, account: String, rows: u32) -> Reply<()> {
        assert_eq!(account, "ana");
        self.0.borrow_mut().push(("início", rows as usize));
        Box::pin(async { Ok(()) })
    }

    fn append(&self, part: AccountPart) -> Reply<()> {
        self.0.borrow_mut().push(match part {
            AccountPart::Decks(rows) => ("decks", rows.len()),
            AccountPart::Cards(rows) => ("deck_cards", rows.len()),
            AccountPart::Collection(rows) => ("collection", rows.len()),
            AccountPart::Locations(rows) => ("locations", rows.len()),
            AccountPart::Tags(rows) => ("custom_tags", rows.len()),
            AccountPart::Shared(rows) => ("multi_deck", rows.len()),
        });
        Box::pin(async { Ok(()) })
    }

    fn read(&self) -> Reply<AccountContent> {
        panic!("quem pergunta é a tela");
    }

    fn finish(&self, _: ImportChoice, _: Option<ImportConfirmation>) -> Reply<AccountAnswer> {
        panic!("quem termina é a tela");
    }

    fn cancel(&self) -> Reply<()> {
        panic!("quem desiste é a tela");
    }

    fn last(&self, _: String) -> Reply<Option<i64>> {
        panic!("ninguém perguntou");
    }
}

#[test]
fn the_account_goes_to_the_store_in_parts() {
    let server = Server::new();
    server.put("collection", (100..2600).map(|id| owned(id, None)));
    let bank = Bank::default();
    run(hand_over(server.download().unwrap(), &bank)).unwrap();
    let expected = [
        ("início", 2512),
        ("decks", 2),
        ("deck_cards", 3),
        ("collection", 1000),
        ("collection", 1000),
        ("collection", 502),
        ("locations", 1),
        ("custom_tags", 1),
        ("multi_deck", 3),
    ];
    assert_eq!(*bank.0.borrow(), expected);
}
