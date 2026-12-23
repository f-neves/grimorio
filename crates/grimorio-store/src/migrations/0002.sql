-- Esquema 2: os nomes que um deck aprendeu.

-- Nomes por que uma linha do deck achou a carta dela numa importação, e que as
-- impressões não trazem, ou trazem sem dizer que valem mais que a face de outra
-- carta. Ficam depois que a linha sai, para a mesma lista dar o mesmo resultado, e
-- só valem nas importações deste deck.
CREATE TABLE deck_names (
  id         TEXT PRIMARY KEY NOT NULL,
  deck_id    TEXT NOT NULL REFERENCES decks (id),
  name       TEXT NOT NULL,              -- normalizado, inteiro ou uma face
  is_face    INTEGER NOT NULL CHECK (is_face IN (0, 1)),
  oracle_id  TEXT NOT NULL,
  rev        INTEGER,
  base       TEXT CHECK (base IS NULL OR json_valid(base)),
  deleted_at INTEGER
) STRICT;

CREATE UNIQUE INDEX deck_names_identity ON deck_names (deck_id, name, is_face, oracle_id)
  WHERE deleted_at IS NULL;
