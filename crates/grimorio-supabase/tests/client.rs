//! O cliente contra um servidor de mentira. Todas as respostas são inventadas.
#![cfg(not(target_arch = "wasm32"))]
#![expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::unnecessary_wraps,
    reason = "teste"
)]

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use grimorio_supabase::{
    Config, Error, Method, Page, Pending, Request, Response, Secret, Select, SessionStorage,
    Supabase, Transport, Unanswered, User,
};
use serde_json::{Value, json};

const HOUR: Duration = Duration::from_secs(3600);
const MINUTE: Duration = Duration::from_secs(60);
const PASSWORD: &str = "senha-inventada";
const KEY: &str = "sb_publishable_inventada";

type Answer = Result<Response, Unanswered>;
type Meanwhile = Box<dyn FnOnce(&World)>;

/// O servidor, o relógio e o lugar da sessão.
#[derive(Default)]
struct World {
    answers: RefCell<VecDeque<(Answer, Option<Meanwhile>)>>,
    sent: RefCell<Vec<Request>>,
    waits: RefCell<Vec<u64>>,
    now: Cell<Duration>,
    stored: RefCell<Option<String>>,
    is_full: Cell<bool>,
}

/// O que se entrega ao cliente.
struct Device(Rc<World>);

impl Transport for Device {
    fn send(&self, request: Request) -> Pending<Answer> {
        self.0.sent.borrow_mut().push(request);
        let world = self.0.clone();
        Box::pin(async move {
            let next = world.answers.borrow_mut().pop_front();
            let (answer, meanwhile) = next.expect("pedido a mais");
            if let Some(meanwhile) = meanwhile {
                meanwhile(&world);
            }
            answer
        })
    }

    fn wait(&self, time: Duration) -> Pending<()> {
        self.0.waits.borrow_mut().push(time.as_secs());
        Box::pin(async {})
    }

    fn now(&self) -> Duration {
        self.0.now.get()
    }
}

impl SessionStorage for Device {
    fn get(&self) -> Option<String> {
        self.0.stored.borrow().clone()
    }

    fn set(&self, text: &str) -> bool {
        if !self.0.is_full.get() {
            self.0.stored.replace(Some(text.to_owned()));
        }
        !self.0.is_full.get()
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

fn says(status: u16, body: &Value) -> Answer {
    Ok(Response {
        status,
        content_range: None,
        body: body.to_string().into_bytes(),
    })
}

fn rows(range: &str, body: &Value) -> Answer {
    let mut answer = says(200, body);
    if let Ok(answer) = &mut answer {
        answer.content_range = Some(range.to_owned());
    }
    answer
}

/// A sessão de número `n` do usuário `who`.
fn session(who: &str, n: u32) -> Value {
    json!({
        "access_token": format!("acesso-{n}"),
        "refresh_token": format!("renova-{n}"),
        "token_type": "bearer",
        "expires_in": 3600,
        // Pela hora do servidor, que não se usa.
        "expires_at": 1,
        "user": { "id": who, "email": "alguem@exemplo.invalid", "role": "authenticated" },
    })
}

fn refused(status: u16, code: Option<&str>) -> Error {
    Error::Refused {
        status,
        code: code.map(str::to_owned),
    }
}

fn ended() -> Answer {
    says(
        400,
        &json!({ "code": 400, "error_code": "refresh_token_already_used", "msg": "x" }),
    )
}

impl World {
    fn new() -> (Rc<Self>, Supabase) {
        let world = Rc::new(Self::default());
        world.now.set(HOUR * 500_000);
        let supabase = world.supabase("https://exemplo.invalid");
        (world, supabase)
    }

    /// O cliente deste aparelho para o projeto deste endereço.
    fn supabase(self: &Rc<Self>, url: &str) -> Supabase {
        let config = Config::new(Some(url), Some(KEY));
        let device = Rc::new(Device(self.clone()));
        Supabase::new(config.unwrap(), device.clone(), device)
    }

    /// Já com a sessão 1.
    fn signed_in() -> (Rc<Self>, Supabase, User) {
        let (world, supabase) = Self::new();
        world.answer(says(200, &session("ana", 1)));
        let user = run(supabase.sign_in(" ana@exemplo.invalid ", &Secret::new(PASSWORD)));
        (world, supabase, user.unwrap())
    }

    fn answer(&self, answer: Answer) {
        self.answers.borrow_mut().push_back((answer, None));
    }

    /// Enquanto o pedido ia e voltava, aconteceu isto.
    fn answer_while(&self, answer: Answer, meanwhile: impl FnOnce(&Self) + 'static) {
        let meanwhile: Meanwhile = Box::new(meanwhile);
        self.answers
            .borrow_mut()
            .push_back((answer, Some(meanwhile)));
    }

    fn pass(&self, time: Duration) {
        self.now.set(self.now.get() + time);
    }

    /// Os pedidos desde a última vez, e o acesso com que cada um foi.
    fn asked(&self) -> Vec<(String, String)> {
        assert!(self.answers.borrow().is_empty(), "sobrou resposta");
        let sent = self.sent.take();
        sent.iter()
            .map(|request| (path(request), access(request)))
            .collect()
    }

    fn stored(&self) -> String {
        self.stored.borrow().clone().unwrap_or_default()
    }
}

fn path(request: &Request) -> String {
    let path = request.url.strip_prefix("https://exemplo.invalid");
    path.unwrap().split('&').next().unwrap().to_owned()
}

fn header<'a>(request: &'a Request, name: &str) -> Option<&'a str> {
    let found = request.headers.iter().find(|(key, _)| *key == name);
    found.map(|(_, value)| value.as_str())
}

fn access(request: &Request) -> String {
    assert_eq!(header(request, "apikey"), Some(KEY));
    let bearer = header(request, "Authorization").unwrap();
    bearer.strip_prefix("Bearer ").unwrap().to_owned()
}

fn pair(path: &str, access: &str) -> (String, String) {
    (path.to_owned(), access.to_owned())
}

const READ: &str = "/rest/v1/coisas?select=id,nome";
const RENEW: &str = "/auth/v1/token?grant_type=refresh_token";
const LEAVE: &str = "/auth/v1/logout?scope=local";

fn select() -> Select {
    Select::new("coisas", vec!["id", "nome"], "id", 1000)
}

fn read(supabase: &Supabase, user: &User) -> Result<Page<Value>, Error> {
    run(supabase.read(user, &select()))
}

#[test]
fn signing_in_keeps_the_session_and_not_the_password() {
    let (world, supabase, user) = World::signed_in();
    assert_eq!(user.id, "ana");
    assert_eq!(supabase.user(), Some(user));
    let sent = world.sent.borrow()[0].clone();
    assert_eq!(sent.method, Method::Post);
    assert_eq!(
        sent.url,
        "https://exemplo.invalid/auth/v1/token?grant_type=password"
    );
    assert_eq!(header(&sent, "Content-Type"), Some("application/json"));
    let body: Value = serde_json::from_str(&sent.body.unwrap()).unwrap();
    assert_eq!(
        body,
        json!({ "email": "ana@exemplo.invalid", "password": PASSWORD })
    );
    assert!(!world.stored().contains(PASSWORD));
}

#[test]
fn why_signing_in_fails() {
    let code = |status, code: &str| says(status, &json!({ "code": status, "error_code": code }));
    let page = Ok(Response {
        status: 200,
        content_range: None,
        body: b"<html>rede do hotel</html>".to_vec(),
    });
    for (answer, error) in [
        (code(400, "invalid_credentials"), Error::WrongCredentials),
        (code(400, "email_not_confirmed"), Error::EmailNotConfirmed),
        (code(429, "over_request_rate_limit"), Error::Busy),
        (says(429, &json!({})), Error::Busy),
        (
            code(400, "captcha_failed"),
            refused(400, Some("captcha_failed")),
        ),
        // A forma nova da conta e a do banco.
        (
            says(400, &json!({ "code": "invalid_credentials" })),
            Error::WrongCredentials,
        ),
        (
            says(403, &json!({ "code": "42501" })),
            refused(403, Some("42501")),
        ),
        // Um texto no lugar do código não passa adiante.
        (code(400, "a senha senha-inventada"), refused(400, None)),
        (code(400, "senha-inventada"), refused(400, None)),
        (says(500, &json!("caiu")), refused(500, None)),
        (Err(Unanswered::Offline), Error::Offline),
        (Err(Unanswered::TooBig), Error::TooBig),
        (page, Error::Unreadable("a sessão")),
        (
            says(200, &json!({ "access_token": "a" })),
            Error::Unreadable("a sessão"),
        ),
        (says(200, &session("", 1)), Error::Unreadable("a sessão")),
    ] {
        let (world, supabase) = World::new();
        world.answer(answer);
        let result = run(supabase.sign_in("ana", &Secret::new(PASSWORD)));
        assert_eq!(result, Err(error));
        assert_eq!(supabase.user(), None);
        assert_eq!(world.asked().len(), 1);
    }
}

#[test]
fn a_session_that_cannot_be_kept_is_closed() {
    let (world, supabase) = World::new();
    world.is_full.set(true);
    world.answer(says(200, &session("ana", 1)));
    world.answer(says(204, &json!("")));
    let result = run(supabase.sign_in("ana", &Secret::new(PASSWORD)));
    assert_eq!(result, Err(Error::NotSaved));
    assert_eq!(world.asked()[1], pair(LEAVE, "acesso-1"));
}

#[test]
fn a_session_is_not_replaced_by_another() {
    let (world, supabase, _) = World::signed_in();
    world.asked();
    let kept = world.stored();
    let again = run(supabase.sign_in("bia", &Secret::new(PASSWORD)));
    assert_eq!(again, Err(Error::AlreadySignedIn));
    assert_eq!(world.asked(), []);
    assert_eq!(world.stored(), kept);

    // Outra aba entrou durante o pedido: a daqui é encerrada.
    let (world, supabase) = World::new();
    let other = kept.clone();
    world.answer_while(says(200, &session("bia", 2)), move |world| {
        world.stored.replace(Some(other));
    });
    world.answer(says(204, &json!("")));
    let result = run(supabase.sign_in("bia", &Secret::new(PASSWORD)));
    assert_eq!(result, Err(Error::AlreadySignedIn));
    assert_eq!(world.asked()[1], pair(LEAVE, "acesso-2"));
    assert_eq!(world.stored(), kept);
}

#[test]
fn a_page_comes_with_the_count() {
    let (world, supabase, user) = World::signed_in();
    world.asked();
    world.answer(rows("0-1/5", &json!([{ "id": 1 }, { "id": 2 }])));
    let page = read(&supabase, &user).unwrap();
    assert_eq!((page.rows.len(), page.total), (2, 5));
    let sent = world.sent.borrow()[0].clone();
    assert_eq!((sent.method, &sent.body), (Method::Get, &None));
    assert_eq!(header(&sent, "Prefer"), Some("count=exact"));
    assert_eq!(world.asked(), [pair(READ, "acesso-1")]);

    world.answer(rows("*/0", &json!([])));
    let page = read(&supabase, &user).unwrap();
    assert_eq!((page.rows.len(), page.total), (0, 0));
}

#[test]
fn an_answer_that_is_not_a_page() {
    let (world, supabase, user) = World::signed_in();
    let list = json!([]);
    for (answer, what) in [
        (rows("*/0", &json!({ "message": "x" })), "as linhas"),
        (rows("*/0", &json!("texto")), "as linhas"),
        (says(200, &list), "a contagem"),
        (rows("0-24/*", &list), "a contagem"),
        (rows("0-24", &list), "a contagem"),
        (rows("0-24/-1", &list), "a contagem"),
    ] {
        world.answer(answer);
        assert_eq!(read(&supabase, &user).unwrap_err(), Error::Unreadable(what));
    }
    world.answer(Err(Unanswered::TooBig));
    assert_eq!(read(&supabase, &user).unwrap_err(), Error::TooBig);
}

#[test]
fn a_read_is_asked_again_only_when_it_may_pass() {
    let (world, supabase, user) = World::signed_in();
    world.answer(Err(Unanswered::Offline));
    world.answer(says(503, &json!("")));
    world.answer(rows("*/0", &json!([])));
    assert!(read(&supabase, &user).is_ok());
    assert_eq!(world.waits.take(), [1, 2]);

    for _ in 0..3 {
        world.answer(Err(Unanswered::Offline));
    }
    assert_eq!(read(&supabase, &user).unwrap_err(), Error::Offline);
    assert_eq!(world.waits.take(), [1, 2]);

    let missing = json!({ "code": "42703", "message": "column does not exist" });
    world.answer(says(400, &missing));
    let error = read(&supabase, &user).unwrap_err();
    assert_eq!(error.to_string(), "o servidor recusou: 400 (42703)");
    world.answer(says(429, &json!({})));
    assert_eq!(read(&supabase, &user).unwrap_err(), Error::Busy);
    assert_eq!(world.waits.take(), Vec::<u64>::new());
    world.asked();
}

#[test]
fn the_session_is_renewed_before_it_ends() {
    let (world, supabase, user) = World::signed_in();
    world.asked();
    world.pass(MINUTE * 59);
    world.answer(says(200, &session("ana", 2)));
    world.answer(rows("*/0", &json!([])));
    assert!(read(&supabase, &user).is_ok());
    let sent = world.sent.borrow()[0].clone();
    assert_eq!(
        sent.body.as_deref(),
        Some(r#"{"refresh_token":"renova-1"}"#)
    );
    assert_eq!(world.asked(), [pair(RENEW, KEY), pair(READ, "acesso-2")]);
    // A nova ficou guardada.
    world.answer(rows("*/0", &json!([])));
    assert!(read(&supabase, &user).is_ok());
    assert_eq!(world.asked(), [pair(READ, "acesso-2")]);
}

#[test]
fn a_wrong_clock_does_not_matter() {
    // Errado, mas parado no erro: não renova à toa.
    for wrong in [Duration::ZERO, HOUR * 24 * 365 * 100] {
        let (world, supabase) = World::new();
        world.now.set(wrong);
        world.answer(says(200, &session("ana", 1)));
        let user = run(supabase.sign_in("ana", &Secret::new(PASSWORD))).unwrap();
        world.answer(rows("*/0", &json!([])));
        assert!(read(&supabase, &user).is_ok());
        assert_eq!(world.asked()[1..], [pair(READ, "acesso-1")]);
    }
    // Acertado depois, para trás ou para a frente: renova uma vez e volta ao normal.
    for fixed in [HOUR * 400_000, HOUR * 600_000] {
        let (world, supabase, user) = World::signed_in();
        world.asked();
        world.now.set(fixed);
        world.answer(says(200, &session("ana", 2)));
        for _ in 0..2 {
            world.answer(rows("*/0", &json!([])));
            assert!(read(&supabase, &user).is_ok());
        }
        let expected = [
            pair(RENEW, KEY),
            pair(READ, "acesso-2"),
            pair(READ, "acesso-2"),
        ];
        assert_eq!(world.asked(), expected);
    }
    // Voltou um pouco, e o acesso venceu no servidor antes do que se contava.
    let (world, supabase, user) = World::signed_in();
    world.asked();
    let expired = json!({ "code": "PGRST303", "message": "JWT expired" });
    world.answer(says(401, &expired));
    world.answer(says(200, &session("ana", 2)));
    world.answer(rows("*/0", &json!([])));
    assert!(read(&supabase, &user).is_ok());
    let expected = [
        pair(READ, "acesso-1"),
        pair(RENEW, KEY),
        pair(READ, "acesso-2"),
    ];
    assert_eq!(world.asked(), expected);
    // Recusado também com o novo: não insiste.
    world.answer(says(401, &expired));
    world.answer(says(200, &session("ana", 3)));
    world.answer(says(401, &expired));
    let error = read(&supabase, &user).unwrap_err();
    assert_eq!(error.to_string(), "o servidor recusou: 401 (PGRST303)");
}

#[test]
fn a_renewal_that_fails() {
    // O acesso ainda vale uns segundos: serve, e a sessão fica.
    let (world, supabase, user) = World::signed_in();
    world.asked();
    world.pass(MINUTE * 59);
    world.answer(Err(Unanswered::Offline));
    world.answer(rows("*/0", &json!([])));
    assert!(read(&supabase, &user).is_ok());
    assert_eq!(world.asked()[1], pair(READ, "acesso-1"));

    // Já venceu. Sem rede, com o servidor fora ou com a página de um roteador, a sessão fica.
    world.pass(HOUR);
    let kept = world.stored();
    for (answer, error) in [
        (Err(Unanswered::Offline), "o servidor não respondeu"),
        (says(502, &json!("x")), "o servidor recusou: 502"),
        (says(403, &json!("x")), "o servidor recusou: 403"),
    ] {
        world.answer(answer);
        assert_eq!(read(&supabase, &user).unwrap_err().to_string(), error);
        assert_eq!(world.stored(), kept);
    }

    // O servidor diz que ela acabou.
    world.answer(ended());
    assert_eq!(read(&supabase, &user).unwrap_err(), Error::SignedOut);
    assert_eq!(supabase.user(), None);
    world.asked();
    assert_eq!(read(&supabase, &user).unwrap_err(), Error::SignedOut);
    assert_eq!(world.asked(), []);
}

#[test]
fn another_tab_changes_the_session_during_a_renewal() {
    let with = |who: &str, n| {
        let (world, _) = World::new();
        world.answer(says(200, &session(who, n)));
        let device = Rc::new(Device(world.clone()));
        let config = Config::new(Some("https://exemplo.invalid"), Some(KEY));
        let supabase = Supabase::new(config.unwrap(), device.clone(), device);
        run(supabase.sign_in(who, &Secret::new(PASSWORD))).unwrap();
        world.stored()
    };
    // A outra renovou primeiro, e a daqui foi aceita ou recusada: vale a guardada.
    for answer in [says(200, &session("ana", 2)), ended()] {
        let (world, supabase, user) = World::signed_in();
        world.asked();
        world.pass(HOUR);
        let other = with("ana", 7);
        let kept = other.clone();
        world.answer_while(answer, move |world| {
            world.stored.replace(Some(other));
        });
        world.answer(rows("*/0", &json!([])));
        assert!(read(&supabase, &user).is_ok());
        assert_eq!(world.asked()[1], pair(READ, "acesso-7"));
        assert_eq!(world.stored(), kept);
    }
    // Saiu, ou entrou outra pessoa: a renovada não volta para o lugar.
    for (now, error) in [
        (None, Error::SignedOut),
        (Some(with("bia", 7)), Error::OtherUser),
    ] {
        let (world, supabase, user) = World::signed_in();
        world.pass(HOUR);
        let kept = now.clone();
        world.answer_while(says(200, &session("ana", 2)), move |world| {
            world.stored.replace(now);
        });
        assert_eq!(read(&supabase, &user).unwrap_err(), error);
        assert_eq!(*world.stored.borrow(), kept);
    }
}

#[test]
fn a_session_of_someone_else_is_not_used() {
    let (world, supabase, _) = World::signed_in();
    world.asked();
    let other = User {
        id: "bia".to_owned(),
        email: None,
    };
    assert_eq!(read(&supabase, &other).unwrap_err(), Error::OtherUser);
    assert_eq!(world.asked(), []);
    // A renovação que devolve outra pessoa não troca a guardada.
    let (world, supabase, user) = World::signed_in();
    let kept = world.stored();
    world.pass(HOUR);
    world.answer(says(200, &session("bia", 2)));
    assert_eq!(read(&supabase, &user).unwrap_err(), Error::OtherUser);
    assert_eq!(world.stored(), kept);
}

#[test]
fn leaving_closes_only_this_session() {
    let (world, supabase, _) = World::signed_in();
    world.asked();
    world.answer(says(204, &json!("")));
    assert_eq!(run(supabase.sign_out()), Ok(()));
    assert_eq!(supabase.user(), None);
    assert_eq!(world.asked(), [pair(LEAVE, "acesso-1")]);
    // De novo, não há o que encerrar.
    assert_eq!(run(supabase.sign_out()), Ok(()));
    assert_eq!(world.asked(), []);
}

#[test]
fn leaving_always_clears_this_device() {
    let missing = json!({ "error_code": "session_not_found" });
    for (answer, result) in [
        (says(403, &missing), Ok(())),
        (says(404, &json!({ "code": "user_not_found" })), Ok(())),
        // Quem recusou pode nem ser o servidor da conta: não prova que ela acabou.
        (says(401, &json!({})), Err(refused(401, None))),
        (says(403, &json!("x")), Err(refused(403, None))),
        (says(404, &json!("x")), Err(refused(404, None))),
        (
            says(403, &json!({ "error_code": "no_authorization" })),
            Err(refused(403, Some("no_authorization"))),
        ),
        (Err(Unanswered::Offline), Err(Error::Offline)),
    ] {
        let (world, supabase, _) = World::signed_in();
        world.answer(answer);
        assert_eq!(run(supabase.sign_out()), result);
        assert_eq!(world.stored(), "");
        assert_eq!(world.asked().len(), 2);
    }
    // O acesso venceu no servidor antes do que se contava: renova uma vez e repete.
    let bad = json!({ "error_code": "bad_jwt" });
    for (answer, result) in [
        (says(204, &json!("")), Ok(())),
        (says(403, &bad), Err(refused(403, Some("bad_jwt")))),
    ] {
        let (world, supabase, _) = World::signed_in();
        world.asked();
        world.answer(says(403, &bad));
        world.answer(says(200, &session("ana", 2)));
        world.answer(answer);
        assert_eq!(run(supabase.sign_out()), result);
        let expected = [
            pair(LEAVE, "acesso-1"),
            pair(RENEW, KEY),
            pair(LEAVE, "acesso-2"),
        ];
        assert_eq!(world.asked(), expected);
        assert_eq!(world.stored(), "");
    }
    // Vencida: renova só para poder encerrar, e não guarda a nova.
    let (world, supabase, _) = World::signed_in();
    world.asked();
    world.pass(HOUR);
    world.answer(says(200, &session("ana", 2)));
    world.answer(says(204, &json!("")));
    assert_eq!(run(supabase.sign_out()), Ok(()));
    assert_eq!(world.asked(), [pair(RENEW, KEY), pair(LEAVE, "acesso-2")]);
    assert_eq!(world.stored(), "");
    // Vencida e já encerrada lá, ou sem rede.
    for (answer, result) in [
        (ended(), Ok(())),
        (Err(Unanswered::Offline), Err(Error::Offline)),
    ] {
        let (world, supabase, _) = World::signed_in();
        world.pass(HOUR);
        world.answer(answer);
        assert_eq!(run(supabase.sign_out()), result);
        assert_eq!(world.stored(), "");
    }
}

#[test]
fn a_stored_text_that_is_not_a_session() {
    for text in ["", "null", "{}", "[1]", r#"{"access":"a"}"#, "lixo"] {
        let (world, supabase) = World::new();
        world.stored.replace(Some(text.to_owned()));
        assert_eq!(supabase.user(), None, "{text}");
        assert_eq!(run(supabase.sign_out()), Ok(()));
        assert_eq!(world.asked(), []);
    }
}

/// O acesso de um projeto não vai para o servidor de outro.
#[test]
fn a_session_of_another_project_is_not_used() {
    let (world, _, user) = World::signed_in();
    world.asked();
    let other = world.supabase("https://outro.invalid");
    assert_eq!(other.user(), None);
    assert_eq!(read(&other, &user).unwrap_err(), Error::SignedOut);
    assert_eq!(world.asked(), []);
    // Dá para entrar no novo, e a sessão dele toma o lugar.
    world.answer(says(200, &session("bia", 2)));
    let entered = run(other.sign_in("bia", &Secret::new(PASSWORD))).unwrap();
    assert_eq!(entered.id, "bia");
    let first = world.supabase("https://exemplo.invalid");
    assert_eq!(first.user(), None);
    world.sent.borrow_mut().clear();

    // Sair não manda a sessão a quem não a deu.
    assert_eq!(run(first.sign_out()), Ok(()));
    assert_eq!(world.asked(), []);
    assert_eq!(*world.stored.borrow(), None);
}

/// Trocar de usuário ou sair enquanto a resposta vinha: ela já não é de quem está aqui.
#[test]
fn an_answer_that_comes_after_the_user_left() {
    for (now, error) in [(Some("bia"), Error::OtherUser), (None, Error::SignedOut)] {
        let (world, supabase, user) = World::signed_in();
        world.answer_while(rows("0-0/1", &json!([{ "id": 1 }])), move |world| {
            let text = world.stored.take().unwrap();
            let text = now.map(|now| text.replace("\"ana\"", &format!("\"{now}\"")));
            world.stored.replace(text);
        });
        assert_eq!(read(&supabase, &user).unwrap_err(), error);
    }
}

#[test]
fn nothing_shows_the_secrets() {
    let (world, supabase, user) = World::signed_in();
    world.answer(rows("0-0/1", &json!([{ "id": 1, "nome": "Meu deck" }])));
    let after = select().after("Meu deck".to_owned());
    let page = run(supabase.read::<Value>(&user, &after)).unwrap();
    let secret = Secret::new(PASSWORD);
    let answer = says(200, &session("ana", 1)).unwrap();
    let config = Config::new(Some("https://exemplo.invalid"), Some(KEY));
    let mut shown =
        format!("{secret:?} {supabase:?} {user:?} {page:?} {after:?} {answer:?} {config:?}");
    let _ = write!(shown, "{:?}", world.sent.borrow());
    world.asked();

    // O que o servidor escreve num erro também não passa.
    let leak = format!("{PASSWORD} acesso-1 Meu deck");
    let body = json!({ "code": leak, "error_code": leak, "message": leak, "msg": leak });
    world.stored.take();
    for status in [200, 400, 401, 403, 404, 422] {
        world.answer(says(status, &body));
        let error = run(supabase.sign_in("ana", &secret)).unwrap_err();
        let _ = write!(shown, "{error:?} {error}");
    }
    for hidden in [
        PASSWORD,
        "acesso-",
        "renova-",
        "publishable",
        "alguem@",
        "\"ana",
        "Meu",
        "senha",
    ] {
        assert!(!shown.contains(hidden), "{hidden}: {shown}");
    }
    assert!(shown.contains("<oculto>"));
}
