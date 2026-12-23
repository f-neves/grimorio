-- Dados de um banco na versão 1, para o teste de subida.

INSERT INTO decks (id, name, format, cover_id, is_virtual, sort_order, created_at, rev, base, deleted_at) VALUES
  ('d1', 'Um deck', 'modern', 'opt-pt', 0, 0, 1, 7, '{"name":"Antes"}', NULL),
  ('d2', 'Só uma lista', NULL, NULL, 1, 1, 2, NULL, NULL, NULL),
  ('d3', 'Apagado', 'commander', NULL, 0, 2, 3, 9, '{}', 50);

INSERT INTO printings VALUES
  ('opt-pt', 'opt', 'dom', '60', 'pt', 'Opt', 'Optar', 'Instant', 'Scry 1.', '{U}', 1, 'U', 'U', 'normal', 0),
  ('fire-pt', 'fire', 'apc', '128', 'pt', 'Fire // Ice', 'Fogo // Gelo', 'Instant // Instant', '', '{1}{R} // {1}{U}', 4, 'UR', 'UR', 'split', 0);

INSERT INTO printing_names VALUES
  ('opt', 0, 'opt-pt'), ('optar', 0, 'opt-pt'), ('fire // ice', 0, 'fire-pt'),
  ('fogo // gelo', 0, 'fire-pt'), ('gelo', 1, 'fire-pt');

INSERT INTO deck_cards (id, deck_id, zone, printing_id, oracle_id, name, name_norm, finish, proxy, quantity, tags, added_at, rev, base, deleted_at, merged_into) VALUES
  ('c1', 'd1', 'main', 'opt-pt', 'opt', 'Optar', 'optar', 'foil', 0, 4, '["Compra"]', 10, 3, '{"quantity":3}', NULL, NULL),
  ('c2', 'd1', 'main', NULL, NULL, 'Sem edição', 'sem edicao', 'nonfoil', 1, 2, NULL, 11, NULL, NULL, NULL, NULL),
  ('c3', 'd1', 'side', 'opt-pt', 'opt', 'Optar', 'optar', 'foil', 0, 1, '[]', 12, NULL, NULL, 40, 'c1'),
  ('c4', 'd2', 'commander', 'fire-pt', 'fire', 'Fogo // Gelo', 'fogo // gelo', 'etched', 0, 4294967295, NULL, 13, NULL, NULL, NULL, NULL),
  ('c5', 'd3', 'maybe', 'opt-pt', 'opt', 'Opt', 'opt', 'nonfoil', 0, 0, NULL, 14, 1, '{}', 50, NULL);

INSERT INTO locations VALUES
  ('l1', 'Caixa', 'caixa', 'opt-pt', 0, 20, 2, '{}', NULL),
  ('l2', 'Antiga', 'antiga', NULL, 1, 21, NULL, NULL, 60);

INSERT INTO collection (id, location_id, printing_id, oracle_id, name, name_norm, finish, condition, proxy, quantity, for_trade, tags, added_at, rev, base, deleted_at, merged_into) VALUES
  ('k1', 'l1', 'opt-pt', 'opt', 'Optar', 'optar', 'nonfoil', 'NM', 0, 3, 1, '["Troca"]', 30, 5, '{}', NULL, NULL),
  ('k2', NULL, NULL, NULL, 'Sem edição', 'sem edicao', 'foil', 'DMG', 1, 1, 0, NULL, 31, NULL, NULL, NULL, NULL),
  ('k3', 'l2', 'opt-pt', 'opt', 'Optar', 'optar', 'nonfoil', 'SP', 0, 2, 0, '[]', 32, NULL, NULL, 61, 'k1');

INSERT INTO custom_tags VALUES ('t1', 'compra', 'Compra', '#336699', 1, NULL, NULL, NULL);
