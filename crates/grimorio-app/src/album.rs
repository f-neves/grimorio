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
    /// A imagem já não muda: a pessoa disse o que a carta é, e um quadro de depois pode ser de outra.
    is_settled: bool,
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
    /// A última leitura que já não recebe quadro.
    sealed: u32,
    past: VecDeque<Past>,
    wanted: BTreeMap<u32, Wanted>,
    drawer: Option<Drawer>,
}

impl<P> Default for Album<P> {
    fn default() -> Self {
        Self {
            opening: 0,
            best: None,
            sealed: 0,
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
        if self
            .best
            .as_ref()
            .is_some_and(|best| best.reading != reading)
        {
            self.turn(text);
        }
        let is_settled = self.wanted.get(&reading).is_some_and(|own| own.is_settled);
        let is_worse = self.best.as_ref().is_some_and(|best| best.score >= score);
        if reading <= self.sealed || is_settled || is_worse {
            return;
        }
        self.best = Some(Best {
            reading,
            score,
            photo,
        });
    }

    /// Nenhum quadro entra mais até esta leitura. Na pausa a pessoa pode trocar a carta por outra de
    /// mesmo nome, e a leitura segue a mesma.
    pub fn seal(&mut self, reading: u32, text: impl FnOnce(u32) -> String) {
        self.turn(text);
        self.sealed = self.sealed.max(reading);
    }

    /// A leitura de agora acabou: a imagem dela vira JPEG e, se a tela já a pediu e ainda não sabe que
    /// carta é, vai para o lugar da que se guardou no meio.
    fn turn(&mut self, text: impl FnOnce(u32) -> String) {
        let Some(best) = self.best.take() else {
            return;
        };
        self.remember(best.reading, &best.photo, text);
        if let Some(wanted) = self.wanted.get(&best.reading).cloned() {
            self.write(best.reading, wanted);
        }
        while self.past.len() > 1
            && self.past.iter().map(|one| one.jpeg.len()).sum::<usize>() > MEMORY
        {
            self.past.pop_front();
        }
    }

    /// Em JPEG, no lugar da que já houver desta leitura.
    fn remember(&mut self, reading: u32, photo: &P, text: impl FnOnce(u32) -> String) {
        let Some(jpeg) = photo.jpeg() else {
            return;
        };
        self.past.retain(|one| one.reading != reading);
        self.past.push_back(Past {
            reading,
            jpeg,
            text: text(reading),
        });
    }

    /// O texto desta leitura mudou depois de ela virar JPEG: a última palavra pode vir só na saída.
    pub fn said(&mut self, reading: u32, text: &str) {
        if let Some(past) = self.past.iter_mut().find(|one| one.reading == reading) {
            text.clone_into(&mut past.text);
        }
        if let Some(wanted) = self.wanted.get(&reading).cloned() {
            self.write_note(reading, wanted, text.to_owned());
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
        // A de agora em JPEG, sem deixar de procurar um quadro melhor.
        if let Some(best) = self.best.take_if(|best| best.reading == reading) {
            self.remember(reading, &best.photo, text);
            self.best = Some(best);
        }
        let was_settled = self.wanted.get(&reading).is_some_and(|own| own.is_settled);
        let wanted = Wanted {
            id: id_of(opening, reading),
            is_settled: was_settled || right.is_some() || why != KeepWhy::Doubt,
            why,
            right,
        };
        self.write(reading, wanted)
    }

    /// A imagem só troca enquanto a leitura é uma dúvida sem resposta. Por isso, se o aplicativo morre
    /// entre a imagem nova e a nota, a nota de antes ainda serve.
    fn write(&mut self, reading: u32, wanted: Wanted) -> ImageKept {
        let Some(drawer) = &mut self.drawer else {
            return ImageKept::NoFrame;
        };
        let was_settled = self.wanted.get(&reading).is_some_and(|own| own.is_settled);
        let past = self.past.iter().find(|one| one.reading == reading);
        let text = past.map(|past| past.text.clone());
        let text = text.or_else(|| drawer.text(&wanted.id)).unwrap_or_default();
        let jpeg = past.map(|past| &*past.jpeg);
        let jpeg = jpeg.filter(|_| !was_settled || !drawer.has(&wanted.id));
        let kept = drawer.put(&wanted.id, jpeg, &wanted.note(text));
        self.settle(reading, wanted, kept)
    }

    fn write_note(&mut self, reading: u32, wanted: Wanted, text: String) {
        if let Some(drawer) = &mut self.drawer {
            let kept = drawer.put(&wanted.id, None, &wanted.note(text));
            self.settle(reading, wanted, kept);
        }
    }

    /// Só se lembra do que está mesmo no aparelho.
    fn settle(&mut self, reading: u32, wanted: Wanted, kept: ImageKept) -> ImageKept {
        if kept == ImageKept::Saved {
            self.wanted.insert(reading, wanted);
        } else {
            self.wanted.remove(&reading);
        }
        kept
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

    /// Os nomes das guardadas, da mais antiga à mais nova, e a pasta delas.
    pub fn list(&mut self, home: Place) -> (PathBuf, Vec<String>) {
        let drawer = self.drawer(home);
        let ids = drawer.items.iter().map(|item| item.id.clone());
        (drawer.folder.clone(), ids.collect())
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
        (self.best, self.sealed) = (None, 0);
        self.past.clear();
        self.wanted.clear();
    }

    fn drawer(&mut self, home: Place) -> &mut Drawer {
        let drawer = self.drawer.get_or_insert_with(|| Drawer::open(home.folder));
        drawer.free = home.free;
        drawer
    }
}

impl Wanted {
    fn note(&self, text: String) -> Note {
        Note {
            why: self.why,
            right: self.right.clone(),
            text,
        }
    }
}

/// O nome da imagem no aparelho: em ordem, e sem se repetir de uma abertura para outra.
fn id_of(opening: u64, reading: u32) -> String {
    format!("{opening:013}-{reading:06}")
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

    fn has(&self, id: &str) -> bool {
        self.items.iter().any(|item| item.id == id)
    }

    /// Sem `jpeg`, ou sem lugar para ele, só a nota da que já está guardada muda.
    fn put(&mut self, id: &str, jpeg: Option<&[u8]>, note: &Note) -> ImageKept {
        let has_own = self.has(id);
        let Ok(text) = serde_json::to_vec(note) else {
            return ImageKept::NoFrame;
        };
        let image = match jpeg {
            Some(jpeg) => self.put_image(id, jpeg, size(text.len())),
            None => ImageKept::NoFrame,
        };
        if image != ImageKept::Saved && !has_own {
            return image;
        }
        // A nota por último: imagem sem nota é sobra, e sai na próxima abertura.
        let wrote = replace(&self.file(id, "json"), &text);
        self.items.retain(|item| item.id != id);
        let item = item_of(&self.folder, id).filter(|_| wrote.is_ok());
        let Some(item) = item else {
            // Com a nota de antes, ela diria outra carta: melhor nenhuma.
            self.drop_files(id);
            return ImageKept::NoSpace;
        };
        self.items.push(item);
        self.items.sort_by(|a, b| a.id.cmp(&b.id));
        ImageKept::Saved
    }

    fn put_image(&mut self, id: &str, jpeg: &[u8], note: u64) -> ImageKept {
        let need = size(jpeg.len()) + note;
        if self.free < MIN_FREE + need {
            return ImageKept::NoSpace;
        }
        if !self.make_room(id, need) {
            return ImageKept::Full;
        }
        let wrote = replace(&self.file(id, "jpg"), jpeg);
        wrote.map_or(ImageKept::NoSpace, |()| ImageKept::Saved)
    }

    /// Abre lugar para tantos bytes, tirando as dúvidas mais antigas. Se nem sem elas cabe, não tira
    /// nenhuma.
    fn make_room(&mut self, own: &str, need: u64) -> bool {
        let others = || self.items.iter().filter(|item| item.id != own);
        let fixed = others().filter(|item| item.why != KeepWhy::Doubt);
        if fixed.map(|item| item.bytes).sum::<u64>() + need > self.limit {
            return false;
        }
        let doubts = others().filter(|item| item.why == KeepWhy::Doubt);
        let doubts: Vec<String> = doubts.map(|item| item.id.clone()).collect();
        for id in doubts {
            if self.used_without(own) + need <= self.limit {
                break;
            }
            self.remove(&id);
        }
        // A que não saiu do aparelho ainda ocupa.
        self.used_without(own) + need <= self.limit
    }

    fn used_without(&self, own: &str) -> u64 {
        let others = self.items.iter().filter(|item| item.id != own);
        others.map(|item| item.bytes).sum()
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

    /// Tudo o que há na pasta, conhecido ou não. O que não saiu segue na conta.
    fn clear(&mut self) {
        let mut left = BTreeMap::new();
        let files = fs::read_dir(&self.folder).into_iter().flatten().flatten();
        for path in files.map(|file| file.path()) {
            if fs::remove_file(&path).is_err()
                && let Some(id) = path.file_stem().and_then(|name| name.to_str())
            {
                *left.entry(id.to_owned()).or_insert(0) +=
                    fs::metadata(&path).map_or(0, |file| file.len());
            }
        }
        let item = |(id, bytes): (String, u64)| Item {
            why: note_of(&self.file(&id, "json")).map_or(KeepWhy::Doubt, |note| note.why),
            id,
            bytes,
        };
        self.items = left.into_iter().map(item).collect();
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

    #[test]
    fn a_paused_or_answered_reading_takes_no_other_frame() {
        let folder = Folder::new("pausa");
        let mut album = Album::default();
        let keep = |album: &mut Album<Fake>, reading, right| {
            album.keep((0, reading), Doubt, right, folder.place(), text)
        };
        album.offer(1, BAD, Fake(1), text);
        keep(&mut album, 1, None);
        album.seal(1, text);
        // Outra, de mesmo nome, posta na pausa.
        album.offer(1, GOOD, Fake(9), text);
        keep(&mut album, 1, Some(right("Lobo")));
        album.offer(2, BAD, Fake(2), text);
        assert_eq!(folder.kept(), [(1, Doubt)]);
        // Sem pausa, a que já tem resposta também não muda, nem se ela se desfaz.
        keep(&mut album, 2, Some(right("Urso")));
        album.offer(2, GOOD, Fake(9), text);
        keep(&mut album, 2, None);
        album.offer(2, GOOD, Fake(9), text);
        album.offer(3, GOOD, Fake(3), text);
        assert_eq!(folder.kept(), [(1, Doubt), (2, Doubt)]);
        // Pausada antes de ter quadro bom.
        album.seal(4, text);
        album.offer(4, GOOD, Fake(9), text);
        assert_eq!(keep(&mut album, 4, None), ImageKept::NoFrame);
    }

    /// As respostas que estão no aparelho.
    fn names(folder: &Folder) -> Vec<String> {
        let drawer = Drawer::open(folder.0.clone());
        let notes = drawer.items.iter();
        let notes = notes.filter_map(|item| note_of(&drawer.file(&item.id, "json"))?.right);
        notes.map(|right| right.name).collect()
    }

    #[test]
    fn without_room_the_answer_still_changes_or_the_image_goes() {
        let folder = Folder::new("resposta");
        let mut album = Album::default();
        album.offer(1, GOOD, Fake(1), text);
        let keep = |album: &mut Album<Fake>, name, free| {
            let place = Place {
                free,
                ..folder.place()
            };
            album.keep((0, 1), Corrected, Some(right(name)), place, text)
        };
        assert_eq!(keep(&mut album, "Lobo", u64::MAX), ImageKept::Saved);
        assert_eq!(keep(&mut album, "Urso", 0), ImageKept::Saved);
        assert_eq!(names(&folder), ["Urso"]);
        // Cheio, e com uma dúvida sem resposta que ganharia imagem melhor.
        album.offer(2, BAD, Fake(2), text);
        album.keep((0, 2), Doubt, None, folder.place(), text);
        album.offer(2, GOOD, Fake(3), text);
        if let Some(drawer) = album.drawer.as_mut() {
            drawer.limit = 100;
        }
        let kept = album.keep((0, 2), Doubt, Some(right("Gato")), folder.place(), text);
        assert_eq!(kept, ImageKept::Saved);
        assert_eq!(names(&folder), ["Urso", "Gato"]);
        assert_eq!(folder.kept(), [(1, Corrected), (2, Doubt)]);
        // Nem a nota entra.
        let stuck = folder.0.join(id_of(0, 1)).with_extension("novo");
        fs::create_dir_all(stuck).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(keep(&mut album, "Peixe", u64::MAX), ImageKept::NoSpace);
        assert_eq!(names(&folder), ["Gato"]);
    }

    #[test]
    fn what_does_not_leave_the_device_still_counts() {
        let folder = Folder::new("presa");
        let mut album = Album::default();
        for reading in 1..3 {
            album.offer(reading, GOOD, Fake(1), text);
            album.keep((0, reading), Doubt, None, folder.place(), text);
        }
        // Uma pasta no lugar da imagem não se apaga como arquivo.
        let stuck = folder.0.join(id_of(0, 1)).with_extension("jpg");
        let done = fs::remove_file(&stuck).and_then(|()| fs::create_dir_all(&stuck));
        done.unwrap_or_else(|error| panic!("{error}"));
        album.offer(3, GOOD, Fake(3), text);
        if let Some(drawer) = album.drawer.as_mut() {
            drawer.limit = 2_500;
        }
        // A primeira não sai, e a segunda sai por ela.
        album.keep((0, 3), Doubt, None, folder.place(), text);
        let count = album.count(folder.place());
        assert_eq!(count.doubts, 2);
        fs::write(folder.0.join("solta.jpg"), "x").unwrap_or_else(|error| panic!("{error}"));
        let left = album.delete(folder.place());
        assert_eq!((left.corrected, left.doubts), (0, 1));
        assert_eq!(fs::read_dir(&folder.0).map_or(0, Iterator::count), 1);
    }

    #[test]
    fn the_last_word_reaches_the_note_of_a_reading_that_is_over() {
        let folder = Folder::new("palavra");
        let mut album = Album::default();
        album.offer(1, GOOD, Fake(1), text);
        album.keep((0, 1), Doubt, None, folder.place(), text);
        album.seal(1, text);
        album.said(1, "a pergunta da saída");
        let drawer = Drawer::open(folder.0.clone());
        let note = drawer.text(&id_of(0, 1));
        assert_eq!(note.as_deref(), Some("a pergunta da saída"));
    }
}
