-- Default 8ball answers, so /8ball works without importing data from the Python bot.
-- Answers that already exist (e.g. imported earlier) are kept as they are.
INSERT INTO eight_ball_answers (text) VALUES
    ('To je jisté'),
    ('Rozhodně ano'),
    ('Bez pochyb'),
    ('Ano, určitě'),
    ('Můžeš s tím počítat'),
    ('Jak to vidím já, ano'),
    ('S největší pravděpodobností'),
    ('Vypadá to dobře'),
    ('Ano'),
    ('Znamení ukazují na ano'),
    ('S tím nepočítej'),
    ('Moje odpověď je ne'),
    ('Moje zdroje říkají ne'),
    ('Nevypadá to moc dobře'),
    ('Velmi pochybné'),
    ('Odpověď je mlhavá, zkus to znovu'),
    ('Zeptej se později'),
    ('Radši ti to teď neřeknu'),
    ('Teď to nedokážu předpovědět'),
    ('Soustřeď se a zeptej se znovu')
ON CONFLICT DO NOTHING;
