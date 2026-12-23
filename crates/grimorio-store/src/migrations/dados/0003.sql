-- O que a versão 3 acrescenta, para o teste de subida.

INSERT INTO shared_cards VALUES
  ('m1', 'opt', 'Opt', 'opt', 4, 7, '{"quantity":4}', NULL),
  ('m2', NULL, 'Gelo', 'gelo', 0, NULL, NULL, 70);

INSERT INTO imports VALUES
  ('lista', 12345, '["Added"]', 80),
  ('backup:abc:1', 0, '[]', 90);
