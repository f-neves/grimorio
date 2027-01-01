//! A imagem das leituras que a pessoa vai querer rever: a que ficou em dúvida, a corrigida e a mandada
//! ler de novo. De cada leitura, só o melhor quadro.
//!
//! Enquanto a câmera está aberta, as imagens ficam na memória. Só vão para o aparelho as que a tela
//! pede, numa pasta que o Android não copia. Nada daqui vai para registro nem para a internet, e
//! nenhum erro daqui para a leitura.

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::heard::{ImageKept, KeepWhy, KeptImages, RightCard};

/// Quanto as imagens guardadas podem ocupar: umas 220, com 0,45 MB cada.
const LIMIT: u64 = 100_000_000;
/// Com menos do que isto livre no aparelho, nada se guarda.
const MIN_FREE: u64 = 500_000_000;
/// Quanto as imagens em JPEG das leituras desta abertura podem ocupar na memória.
const MEMORY: usize = 16_000_000;

/// O que dá uma imagem.
pub trait Photo {
    /// Em JPEG. `None` se não deu.
    fn jpeg(&self) -> Option<Vec<u8>>;
}

/// Quão bom é um quadro: tem nome, tem rodapé, e quão nítida está a carta.
pub type Score = (bool, bool, f32);

/// Onde as imagens ficam, e quanto o aparelho tem livre.
#[derive(Debug, Clone, Deserialize)]
pub struct Place {
    pub folder: PathBuf,
    pub free: u64,
}

/// O melhor quadro da leitura de agora, ainda sem virar JPEG.
#[derive(Debug)]
struct Best<P> {
    reading: u32,
    score: Score,
    photo: P,
}

/// O de uma leitura que já passou.
#[derive(Debug)]
struct Past {
    reading: u32,
    jpeg: Vec<u8>,
    text: String,
}

/// O que a tela mandou guardar nesta abertura.
#[derive(Debug, Clone)]
struct Wanted {
    id: String,
    why: KeepWhy,
    right: Option<RightCard>,
}

/// O que se escreve ao lado da imagem.
#[derive(Debug, Serialize, Deserialize)]
struct Note {
    why: KeepWhy,
    right: Option<RightCard>,
    /// O que se leu em cada quadro, a resposta e o motivo.
    text: String,
}

#[derive(Debug)]
pub struct Album<P> {
    /// O número desta abertura da câmera, que não se repete nem com o aplicativo fechado. Zero sem nenhuma.
    opening: u64,
    best: Option<Best<P>>,
    past: VecDeque<Past>,
    wanted: BTreeMap<u32, Wanted>,
    drawer: Option<Drawer>,
}

impl<P> Default for Album<P> {
    fn default() -> Self {
        Self {
            opening: 0,
            best: None,
            past: VecDeque::new(),
            wanted: BTreeMap::new(),
            drawer: None,
        }
    }
}

impl<P: Photo> Album<P> {
    /// Outra abertura: o que era da anterior sai da memória. Devolve o número desta.
    pub fn open(&mut self) -> u64 {
        // Duas no mesmo milésimo, ou o relógio atrasado, ainda são duas.
        let next = self.opening + 1;
        self.close();
        self.opening = next.max(now_ms());
        self.opening
    }

    pub const fn opening(&self) -> u64 {
        self.opening
    }

    /// Um quadro desta leitura. `text` é o que se leu até aqui da que estava antes.
    pub fn offer(
        &mut self,
        reading: u32,
        score: Score,
        photo: P,
        text: impl FnOnce(u32) -> String,
    ) {
        match &self.best {
            Some(best) if best.reading == reading && best.score >= score => return,
            Some(best) if best.reading != reading => self.turn(text),
            _ => {}
        }
        self.best = Some(Best {
            reading,
            score,
            photo,
        });
    }

    /// A leitura de agora acabou: a imagem dela vira JPEG e, se a tela já a pediu, vai para o lugar da
    /// que se guardou no meio.
    pub fn turn(&mut self, text: impl FnOnce(u32) -> String) {
        let Some(best) = self.best.take() else {
            return;
        };
        let Some(jpeg) = best.photo.jpeg() else {
            return;
        };
        let text = text(best.reading);
        self.past.retain(|one| one.reading != best.reading);
        self.past.push_back(Past {
            reading: best.reading,
            jpeg,
            text,
        });
        if let Some(wanted) = self.wanted.get(&best.reading).cloned() {
            let _ = self.write(best.reading, &wanted);
        }
        while self.past.len() > 1
            && self.past.iter().map(|one| one.jpeg.len()).sum::<usize>() > MEMORY
        {
            self.past.pop_front();
        }
    }

    /// Guarda a imagem desta leitura desta abertura, ou troca o porquê e a resposta da que já se guardou.
    pub fn keep(
        &mut self,
        (opening, reading): (u64, u32),
        why: KeepWhy,
        right: Option<RightCard>,
        home: Place,
        text: impl FnOnce(u32) -> String,
    ) -> ImageKept {
        // O número da leitura recomeça a cada abertura: o pedido de outra acertaria a imagem errada.
        if opening != self.opening {
            return ImageKept::NoFrame;
        }
        self.drawer(home);
        if self
            .best
            .as_ref()
            .is_some_and(|best| best.reading == reading)
        {
            self.now(text);
        }
        let id = self.wanted.get(&reading).map(|own| own.id.clone());
        let wanted = Wanted {
            id: id.unwrap_or_else(|| new_id(reading)),
            why,
            right,
        };
        let kept = self.write(reading, &wanted);
        if kept == ImageKept::Saved {
            self.wanted.insert(reading, wanted);
        }
        kept
    }

    /// A de agora em JPEG, sem deixar de procurar um quadro melhor.
    fn now(&mut self, text: impl FnOnce(u32) -> String) {
        let Some(best) = &self.best else {
            return;
        };
        let Some(jpeg) = best.photo.jpeg() else {
            return;
        };
        let reading = best.reading;
        self.past.retain(|one| one.reading != reading);
        self.past.push_back(Past {
            reading,
            jpeg,
            text: text(reading),
        });
    }

    fn write(&mut self, reading: u32, wanted: &Wanted) -> ImageKept {
        let past = self.past.iter().find(|one| one.reading == reading);
        let Some(drawer) = &mut self.drawer else {
            return ImageKept::NoFrame;
        };
        let text = past.map(|past| past.text.clone());
        let text = text.or_else(|| drawer.text(&wanted.id)).unwrap_or_default();
        let note = Note {
            why: wanted.why,
            right: wanted.right.clone(),
            text,
        };
        drawer.put(&wanted.id, past.map(|past| &*past.jpeg), &note)
    }

    /// Apaga a desta leitura desta abertura. A da memória fica: a pessoa ainda pode corrigir a carta.
    pub fn forget(&mut self, (opening, reading): (u64, u32), home: Place) {
        if opening != self.opening {
            return;
        }
        self.drawer(home);
        if let (Some(wanted), Some(drawer)) = (self.wanted.remove(&reading), &mut self.drawer) {
            drawer.remove(&wanted.id);
        }
    }

    pub fn count(&mut self, home: Place) -> KeptImages {
        self.drawer(home).count()
    }

    /// Apaga todas as guardadas. Diz quantas ficaram, se alguma não saiu.
    pub fn delete(&mut self, home: Place) -> KeptImages {
        self.wanted.clear();
        let drawer = self.drawer(home);
        drawer.clear();
        drawer.count()
    }

    /// A tela fechou: nada fica na memória.
    pub fn close(&mut self) {
        self.best = None;
        self.past.clear();
        self.wanted.clear();
    }

    fn drawer(&mut self, home: Place) -> &mut Drawer {
        let drawer = self.drawer.get_or_insert_with(|| Drawer::open(home.folder));
        drawer.free = home.free;
        drawer
    }
}

/// O nome da imagem no aparelho. O número da leitura recomeça a cada abertura, e a hora não.
fn new_id(reading: u32) -> String {
    format!("{:013}-{reading}", now_ms())
}

fn now_ms() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |now| u64::try_from(now.as_millis()).unwrap_or(u64::MAX))
}

/// Uma imagem no aparelho, com a nota dela.
#[derive(Debug)]
struct Item {
    id: String,
    why: KeepWhy,
    bytes: u64,
}

/// A pasta das guardadas. De cada uma, a imagem e a nota.
#[derive(Debug)]
struct Drawer {
    folder: PathBuf,
    /// Da mais antiga à mais nova.
    items: Vec<Item>,
    free: u64,
    limit: u64,
}

impl Drawer {
    /// O que há na pasta. O que ficou pela metade sai.
    fn open(folder: PathBuf) -> Self {
        let mut items = Vec::new();
        let files = fs::read_dir(&folder).into_iter().flatten().flatten();
        for path in files.map(|file| file.path()) {
            let id = path.file_stem().and_then(|name| name.to_str());
            let item = id.filter(|_| path.extension().is_some_and(|kind| kind == "json"));
            let item = item.and_then(|id| item_of(&folder, id));
            let is_image = path.extension().is_some_and(|kind| kind == "jpg");
            if let Some(item) = item {
                items.push(item);
            } else if !(is_image && path.with_extension("json").exists()) {
                let _ = fs::remove_file(&path);
            }
        }
        items.sort_by(|a: &Item, b| a.id.cmp(&b.id));
        Self {
            folder,
            items,
            free: 0,
            limit: LIMIT,
        }
    }

    fn file(&self, id: &str, kind: &str) -> PathBuf {
        self.folder.join(format!("{id}.{kind}"))
    }

    fn text(&self, id: &str) -> Option<String> {
        Some(note_of(&self.file(id, "json"))?.text)
    }

    /// Sem `jpeg`, só a nota muda.
    fn put(&mut self, id: &str, jpeg: Option<&[u8]>, note: &Note) -> ImageKept {
        let has_own = self.items.iter().any(|item| item.id == id);
        if jpeg.is_none() && !has_own {
            return ImageKept::NoFrame;
        }
        let Ok(text) = serde_json::to_vec(note) else {
            return ImageKept::NoFrame;
        };
        if let Some(jpeg) = jpeg {
            let need = size(jpeg.len() + text.len());
            if self.free < MIN_FREE + need {
                return ImageKept::NoSpace;
            }
            if !self.make_room(id, need) {
                return ImageKept::Full;
            }
        }
        // A nota por último: imagem sem nota é sobra, e sai na próxima abertura.
        let image = jpeg.map_or(Ok(()), |jpeg| replace(&self.file(id, "jpg"), jpeg));
        let wrote = image.and_then(|()| replace(&self.file(id, "json"), &text));
        self.items.retain(|item| item.id != id);
        let Some(item) = item_of(&self.folder, id) else {
            self.drop_files(id);
            return ImageKept::NoSpace;
        };
        self.items.push(item);
        self.items.sort_by(|a, b| a.id.cmp(&b.id));
        if wrote.is_ok() {
            ImageKept::Saved
        } else {
            ImageKept::NoSpace
        }
    }

    /// Abre lugar para tantos bytes, tirando as dúvidas mais antigas. Se nem sem elas cabe, não tira
    /// nenhuma.
    fn make_room(&mut self, own: &str, need: u64) -> bool {
        let others = || self.items.iter().filter(|item| item.id != own);
        let used: u64 = others().map(|item| item.bytes).sum();
        let mut over = (used + need).saturating_sub(self.limit);
        let doubts = others().filter(|item| item.why == KeepWhy::Doubt);
        let mut out = Vec::new();
        for item in doubts {
            if over == 0 {
                break;
            }
            over = over.saturating_sub(item.bytes);
            out.push(item.id.clone());
        }
        if over > 0 {
            return false;
        }
        for id in out {
            self.remove(&id);
        }
        true
    }

    fn remove(&mut self, id: &str) {
        self.drop_files(id);
        // A que não saiu segue na conta.
        let (folder, items) = (&self.folder, &mut self.items);
        items.retain(|item| item.id != id || folder.join(format!("{id}.jpg")).exists());
    }

    /// A imagem primeiro: se só ela sai, a nota sozinha é sobra.
    fn drop_files(&self, id: &str) {
        for kind in ["jpg", "json"] {
            let _ = fs::remove_file(self.file(id, kind));
        }
    }

    fn clear(&mut self) {
        let ids: Vec<String> = self.items.iter().map(|item| item.id.clone()).collect();
        for id in ids {
            self.remove(&id);
        }
    }

    fn count(&self) -> KeptImages {
        let doubts = self.items.iter().filter(|item| item.why == KeepWhy::Doubt);
        let doubts = doubts.count();
        let [corrected, doubts] = [self.items.len() - doubts, doubts]
            .map(|count| u32::try_from(count).unwrap_or(u32::MAX));
        KeptImages {
            corrected,
            doubts,
            bytes: self.items.iter().map(|item| item.bytes).sum(),
            limit: self.limit,
        }
    }
}

fn size(bytes: usize) -> u64 {
    u64::try_from(bytes).unwrap_or(u64::MAX)
}

fn note_of(path: &Path) -> Option<Note> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

fn item_of(folder: &Path, id: &str) -> Option<Item> {
    let [image, note] = ["jpg", "json"].map(|kind| folder.join(format!("{id}.{kind}")));
    let bytes = fs::metadata(image).ok()?.len() + fs::metadata(&note).ok()?.len();
    Some(Item {
        id: id.to_owned(),
        why: note_of(&note)?.why,
        bytes,
    })
}

/// Escreve ao lado e põe no lugar: o que estava ali só sai com o novo inteiro.
fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let new = path.with_extension("novo");
    let wrote = fs::write(&new, bytes).and_then(|()| fs::rename(&new, path));
    if wrote.is_err() {
        let _ = fs::remove_file(&new);
    }
    wrote
}

#[cfg(test)]
mod tests {
    use super::KeepWhy::{Corrected, Doubt, Reread};
    use super::*;

    struct Fake(u8);

    impl Photo for Fake {
        fn jpeg(&self) -> Option<Vec<u8>> {
            (self.0 > 0).then(|| vec![self.0; 1_000])
        }
    }

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder =
                std::env::temp_dir().join(format!("grimorio-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&folder);
            Self(folder)
        }

        fn place(&self) -> Place {
            Place {
                folder: self.0.clone(),
                free: 10_000_000_000,
            }
        }

        /// O primeiro ponto de cada imagem guardada, da mais antiga à mais nova, e o porquê.
        fn kept(&self) -> Vec<(u8, KeepWhy)> {
            let drawer = Drawer::open(self.0.clone());
            let of = |item: &Item| {
                let jpeg = fs::read(drawer.file(&item.id, "jpg")).unwrap_or_default();
                (jpeg.first().copied().unwrap_or_default(), item.why)
            };
            drawer.items.iter().map(of).collect()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn text(reading: u32) -> String {
        format!("texto {reading}")
    }

    const GOOD: Score = (true, true, 9.0);
    const BAD: Score = (true, false, 50.0);

    fn right(name: &str) -> RightCard {
        RightCard {
            name: name.to_owned(),
            ..RightCard::default()
        }
    }

    #[test]
    fn nothing_goes_to_the_device_before_it_is_asked_for() {
        let folder = Folder::new("pedida");
        let mut album = Album::default();
        for reading in 1..4 {
            album.offer(reading, GOOD, Fake(1), text);
        }
        assert!(!folder.0.exists());
        assert_eq!(album.count(folder.place()).doubts, 0);
        let kept = album.keep((0, 2), Corrected, Some(right("Lobo")), folder.place(), text);
        assert_eq!(kept, ImageKept::Saved);
        assert_eq!(folder.kept(), [(1, Corrected)]);
        // Uma que não passou pela câmera, e uma depois de a tela fechar.
        let doubt = |album: &mut Album<Fake>, reading| {
            album.keep((0, reading), Doubt, None, folder.place(), text)
        };
        assert_eq!(doubt(&mut album, 9), ImageKept::NoFrame);
        album.close();
        assert_eq!(doubt(&mut album, 1), ImageKept::NoFrame);
        assert_eq!(folder.kept().len(), 1, "a guardada fica");
    }

    #[test]
    fn the_best_frame_stays_even_if_it_comes_later() {
        let folder = Folder::new("melhor");
        let mut album = Album::default();
        album.offer(1, BAD, Fake(1), text);
        album.keep((0, 1), Doubt, None, folder.place(), text);
        assert_eq!(folder.kept(), [(1, Doubt)]);
        album.offer(1, GOOD, Fake(2), text);
        album.offer(1, BAD, Fake(3), text);
        album.offer(2, GOOD, Fake(4), text);
        assert_eq!(folder.kept(), [(2, Doubt)]);
    }

    #[test]
    fn one_reading_has_one_image_and_the_last_word_counts() {
        let folder = Folder::new("uma");
        let mut album = Album::default();
        album.offer(1, GOOD, Fake(1), text);
        let keep = |album: &mut Album<Fake>, why, right| {
            album.keep((0, 1), why, right, folder.place(), text)
        };
        keep(&mut album, Doubt, None);
        keep(&mut album, Corrected, Some(right("Lobo")));
        assert_eq!(folder.kept(), [(1, Corrected)]);
        // O Desfazer.
        keep(&mut album, Doubt, None);
        // A imagem já saiu da memória: a nota ainda muda, e o texto lido fica.
        album.best = None;
        album.past.clear();
        assert_eq!(
            keep(&mut album, Reread, Some(right("Urso"))),
            ImageKept::Saved
        );
        let drawer = Drawer::open(folder.0.clone());
        let note = note_of(&drawer.file(&drawer.items[0].id, "json"));
        let note = note.map(|note| (note.why, note.right, note.text));
        assert_eq!(note, Some((Reread, Some(right("Urso")), text(1))));
        album.forget((0, 1), folder.place());
        assert_eq!(folder.kept(), []);
        assert_eq!(keep(&mut album, Doubt, None), ImageKept::NoFrame);
    }

    #[test]
    fn a_full_drawer_drops_the_oldest_doubts_and_never_the_corrected() {
        let folder = Folder::new("cheia");
        let mut album = Album::default();
        let mut keep = |reading: u8, why| {
            album.offer(reading.into(), GOOD, Fake(reading), text);
            album.count(folder.place());
            // Cabem três.
            album
                .drawer
                .as_mut()
                .into_iter()
                .for_each(|drawer| drawer.limit = 3_500);
            album.keep((0, reading.into()), why, None, folder.place(), text)
        };
        for (reading, why) in [(1, Doubt), (2, Corrected), (3, Doubt), (4, Doubt)] {
            assert_eq!(keep(reading, why), ImageKept::Saved);
        }
        assert_eq!(folder.kept(), [(2, Corrected), (3, Doubt), (4, Doubt)]);
        for reading in [5, 6] {
            assert_eq!(keep(reading, Reread), ImageKept::Saved);
        }
        assert_eq!(keep(7, Corrected), ImageKept::Full);
        assert_eq!(folder.kept(), [(2, Corrected), (5, Reread), (6, Reread)]);
    }

    #[test]
    fn a_device_without_room_keeps_nothing() {
        let folder = Folder::new("sem-lugar");
        let mut album = Album::default();
        album.offer(1, GOOD, Fake(1), text);
        let place = Place {
            free: MIN_FREE,
            ..folder.place()
        };
        assert_eq!(
            album.keep((0, 1), Doubt, None, place, text),
            ImageKept::NoSpace
        );
        assert_eq!(folder.kept(), []);
    }

    #[test]
    fn deleting_takes_everything_and_leftovers_go_on_opening() {
        let folder = Folder::new("apaga");
        let mut album = Album::default();
        for reading in 1..4 {
            album.offer(reading, GOOD, Fake(1), text);
            album.keep((0, reading), Doubt, None, folder.place(), text);
        }
        album.keep((0, 2), Reread, None, folder.place(), text);
        let kept = album.count(folder.place());
        assert_eq!((kept.corrected, kept.doubts), (1, 2));
        let left = album.delete(folder.place());
        assert_eq!((left.corrected, left.doubts, left.bytes), (0, 0, 0));
        // A leitura seguinte não traz de volta a que se apagou.
        album.offer(4, GOOD, Fake(1), text);
        let files = || fs::read_dir(&folder.0).map_or(0, Iterator::count);
        assert_eq!(files(), 0);
        for name in ["1-1.jpg", "2-1.novo", "3-1.json"] {
            fs::write(folder.0.join(name), "x").unwrap_or_else(|error| panic!("{error}"));
        }
        assert_eq!(folder.kept(), []);
        assert_eq!(files(), 0);
    }

    #[test]
    fn the_memory_has_a_limit() {
        struct Big;
        impl Photo for Big {
            fn jpeg(&self) -> Option<Vec<u8>> {
                Some(vec![0; MEMORY / 4 + 1])
            }
        }
        let mut album = Album::default();
        for reading in 1..9 {
            album.offer(reading, GOOD, Big, text);
        }
        let left: Vec<u32> = album.past.iter().map(|one| one.reading).collect();
        assert_eq!(left, [5, 6, 7]);
    }

    #[test]
    fn a_request_of_another_opening_touches_nothing() {
        let folder = Folder::new("outra");
        let mut album = Album::default();
        let old = album.open();
        album.offer(1, GOOD, Fake(1), text);
        let keep = |album: &mut Album<Fake>, opening, name| {
            album.keep(
                (opening, 1),
                Corrected,
                Some(right(name)),
                folder.place(),
                text,
            )
        };
        assert_eq!(keep(&mut album, old, "Lobo"), ImageKept::Saved);
        // A leitura 1 de agora é outra carta.
        let new = album.open();
        assert!(new > old);
        album.offer(1, GOOD, Fake(2), text);
        assert_eq!(keep(&mut album, old, "Urso"), ImageKept::NoFrame);
        assert_eq!(folder.kept(), [(1, Corrected)]);
        assert_eq!(keep(&mut album, new, "Gato"), ImageKept::Saved);
        // O pedido atrasado, com a de agora já guardada.
        assert_eq!(keep(&mut album, old, "Urso"), ImageKept::NoFrame);
        album.forget((old, 1), folder.place());
        assert_eq!(folder.kept(), [(1, Corrected), (2, Corrected)]);
        let drawer = Drawer::open(folder.0.clone());
        let names = drawer.items.iter().filter_map(|item| {
            let note = note_of(&drawer.file(&item.id, "json"))?;
            Some(note.right?.name)
        });
        assert_eq!(names.collect::<Vec<_>>(), ["Lobo", "Gato"]);
    }
}
