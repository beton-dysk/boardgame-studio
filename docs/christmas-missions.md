# Kampania świąteczna (misje 101–111)

Zestaw 11 misji na rodzinną grę świąteczną, zbudowany z modułów „Nocnej zmiany" i z samych mieszanek kabli. Misje są danymi w `crates/wire-coop/data/christmas-missions.json` (numery 101+, ids `xmas-*`). Serwer i laboratorium widzą je razem z misjami przykładowymi (`MissionSet::available()`), więc można je rozegrać i obejrzeć w kliencie WWW. Symulator czyta je z pliku:

```sh
wire-sim --missions-file crates/wire-coop/data/christmas-missions.json --compare --games 2000
```

## Jak liczono

- Bot: `deduction` na każdym miejscu (to dobry, ale nie idealny gracz; ludzie wygrywają zwykle rzadziej, więc liczby służą głównie do porównań między misjami).
- 2000 gier na misję i liczbę graczy, ziarno 1, 95% przedział ufności to około ±2 punkty procentowe.
- Zasady podstawowe: karty pomocnika (podwójny wykrywacz) włączone, bez wyposażenia, limit błędów równy liczbie graczy (żadna z misji nie ustawia własnego limitu, bo stały limit zmienia trudność dla każdej liczby graczy inaczej).
- Cel krzywej trudności: pierwsze misje około 70–80% przy 3–4 graczach, ostatnie około 35–50%.

## Tabela misji

Skład kabli w kolumnie „Moduły i zasady": czerwony kabel kończy grę po wskazaniu, żółte kable są „neutralne" i tnie się je parami. Moduły mają kody z talii „Nocna zmiana: Karty misji" (A cel, B świat, W wyzwalacz, D silnik, Z zdolność).


| Nr | Misja | Moduły i zasady | 2 graczy | 3 graczy | 4 graczy | 5 graczy |
|---|---|---|---|---|---|---|
| 101 | Kolekcja pod choinką | A6 Kolekcjoner (12 cyfr) | 90% | 74% | 84% | 81% |
| 102 | Prezent z pomyłki | A0 Standard + W4 Pomyłka (Z1–Z4) | 83% | 71% | 77% | 74% |
| 103 | Cicha noc | zwykła: 0 czerwonych, 0 żółtych | 82% | 67% | 69% | 63% |
| 104 | Lampki w rządku | A2 Progresja (4 cyfry, łagodna) | 78% | 69% | 62% | 44% |
| 105 | Żółta girlanda | zwykła: 0 czerwonych, 2 żółte | 80% | 65% | 63% | 55% |
| 106 | Dyżur z bombą | A3 VIP + D7 Bomba w ręku | 80% | 52% | 60% | 57% |
| 107 | Rdzeń choinki | A4 Rdzeń | 74% | 54% | 59% | 50% |
| 108 | Bombki pod drzewkiem | A5 Pola minowe + W3 Zamknięcie cyfry (Z1, Z4) | 84% | 49% | 48% | 35% |
| 109 | Zwarcie w girlandzie | A4 Rdzeń + W4 Pomyłka (Z1, Z4, Z7) | 66% | 43% | 44% | 35% |
| 110 | Dwie czerwone żyły | zwykła: 2 czerwone, 0 żółtych | 76% | 45% | 37% | 26% |
| 111 | Krzywe znaczniki | B5 Znaczniki (±1) + A3 VIP + W4 Pomyłka (Z1, Z4) | 67% | 39% | 39% | 26% |

Średnia z 3 i 4 graczy (krzywa trudności): 101: 79%, 102: 74%, 103: 68%, 104: 66%, 105: 64%, 106: 56%, 107: 56%, 108: 48%, 109: 44%, 110: 41%, 111: 39%.

### Krzywa trudności

Cel został osiągnięty dla 3 i 4 graczy: misje 101–103 wygrywają 68–79%, a ostatnie trzy (109–111) 39–44%. Krzywa maleje równomiernie, choć 104 i 105 oraz 106 i 107 leżą obok siebie (różnica poniżej błędu pomiaru).

Odstępstwa:

- Dla **2 graczy** wszystkie misje są łatwiejsze (66–90%), bo przy tej liczbie graczy każdy ma dwa stojaki, a limit błędów to tylko 2. Kampania jest pomyślana na 3–4 graczy.
- Dla **5 graczy** misje z czerwonymi kablami i znacznikami o ±1 (104, 108, 110, 111) są wyraźnie trudniejsze (26–44%). Kabli jest tyle samo, a każdy gracz widzi mniej.
- Żadna misja nie ustawia własnego limitu błędów. Przy stałym limicie trudność zależałaby od liczby graczy znacznie silniej niż przy limicie równym liczbie graczy (np. limit 4 daje przy zwykłej misji 98% dla 2 i 33% dla 5 graczy).
- Misja 103 jest najprostszą misją bez dodatków i wygrywa około 68%, czyli nieco poniżej pożądanych 70%. Łatwiejszą wersję dają tylko moduły (np. misja 101 lub 102).


## Teksty kart

### 101. Kolekcja pod choinką

*Pod choinką leży więcej paczek, niż zdążycie rozpakować. Wystarczy, że z każdego rodzaju zbierzecie choć jedną parę.*

**Kable:** Cyfry 1–12, po 4 sztuki, 2 żółte (między 5 a 6). Bez czerwonych.

- Wygrywacie, gdy z każdej z 12 cyfr przetniecie co najmniej 2 kable.
- Resztę kabli, także żółte, możecie zostawić.

### 102. Prezent z pomyłki

*Choinka mruga, a każda pomyłka strąca z gałęzi coś pożytecznego. Błądzenie po ciemku jeszcze się opłaca.*

**Kable:** Cyfry 1–12, po 4 sztuki, 1 czerwony (między 6 a 7), 2 żółte (między 5 a 6). Talia zdolności: Z1 Podgląd, Z2 Darmowe cięcie, Z3 Bezpiecznik, Z4 Latarka.

- Po każdej pomyłce (oprócz tej w darmowym cięciu) dobierzcie zdolność: potasujcie Z1–Z4, wylosujcie jedną i wykonajcie ją.
- Użytą kartę wsuńcie z powrotem do talii.

### 103. Cicha noc

*Wszyscy już śpią, tylko wy nie. Zwykła nocna zmiana: same cyfry i żadnych niespodzianek.*

**Kable:** Cyfry 1–12, po 4 sztuki. Bez żółtych i czerwonych.

- Zasady bez zmian, to rozgrzewka.
- Życia: tyle, ilu graczy.

### 104. Lampki w rządku

*Lampki na choince zapala się po kolei, od mniejszej cyfry do większej. Jedna pomyłka cofa was o krok, ale nie gasi całej girlandy.*

**Kable:** Cyfry 1–12, po 4 sztuki, 1 czerwony (między 6 a 7), 2 żółte (między 5 a 6).

- Wygrywacie, gdy przetniecie jedna po drugiej 4 kolejne cyfry rosnąco (np. 7-8-9-10). Pozostałe kable nie mają znaczenia.
- Pomyłka cofa serię o jedną cyfrę. Inne cięcia jej nie przerywają.
- Przegrywacie też, gdy w grze nie da się już ułożyć 4 kolejnych cyfr.

### 105. Żółta girlanda

*Na choince zawisły dwa żółte łańcuchy bez numerów. Trzeba je zdjąć razem z całą resztą.*

**Kable:** Cyfry 1–12, po 4 sztuki, 2 żółte (między 5 a 6). Bez czerwonych.

- Zasady bez zmian, zmienia się tylko skład kabli.
- Życia: tyle, ilu graczy.

### 106. Dyżur z bombą

*Dziś jeden z was dyżuruje przy rozdzielni i wszystko kręci się wokół niego. Tymczasem bomba krąży od stołu do stołu.*

**Kable:** Cyfry 1–12, po 4 sztuki, 1 czerwony (między 6 a 7), 2 żółte (między 5 a 6). Żeton Bomba.

- Wylosujcie VIP-a. Wygrywacie, gdy wszystkie jego kable są przecięte. Pozostali mogą zostać z kablami.
- Żeton Bomba na starcie trzyma kapitan. Kto go ma, nie może strzelać, może tylko ciąć solo albo pasować. Pytać o jego kable wolno.
- Po każdym przecięciu bomba idzie w lewo.

### 107. Rdzeń choinki

*Wszystko zależy od jednego gracza, ale on musi poczekać: reszta ekipy najpierw robi mu miejsce.*

**Kable:** Cyfry 1–12, po 4 sztuki, 2 żółte (między 5 a 6). Bez czerwonych.

- Wylosujcie VIP-a. Musi mieć dwa kable o tej samej cyfrze, a jeśli nie ma, losujcie innego.
- Wygrywacie, gdy wszystkie kable VIP-a są przecięte.
- Ostatniego kabla VIP-a nie wolno przeciąć, dopóki ktoś inny ma jeszcze kable.

### 108. Bombki pod drzewkiem

*Ktoś rozsypał pod drzewkiem szklane bombki, które lepiej omijać. Za to każda zamknięta cyfra wynagradza ostrożnych.*

**Kable:** Cyfry 1–12, po 4 sztuki, 1 czerwony (między 6 a 7), 2 żółte (między 5 a 6). Talia zdolności: Z1 Podgląd, Z4 Latarka.

- Odkryjcie 2 cyfry: kable z tymi cyframi są zaminowane i nie trzeba ich przecinać. Wygrywacie, gdy wszystkie niezaminowane kable są przecięte.
- Zaminowanej cyfry nie można nazwać. Wskazanie zaminowanego kabla (cokolwiek powiesz) kosztuje 2 życia, a kabel zostaje odkryty i wychodzi z gry.
- Gdy przetniecie ostatni kabel jakiejś cyfry, dobierzcie zdolność: potasujcie Z1 i Z4, wylosujcie jedną.

### 109. Zwarcie w girlandzie

*Girlanda iskrzy za każdym razem, gdy ktoś się pomyli. Czasem iskra oświetli drogę, a czasem przepali bezpiecznik.*

**Kable:** Cyfry 1–12, po 4 sztuki, 2 żółte (między 5 a 6). Bez czerwonych. Talia zdolności: Z1 Podgląd, Z4 Latarka, Z7 Zwarcie.

- Wylosujcie VIP-a z dwoma kablami o tej samej cyfrze. Wygrywacie, gdy wszystkie jego kable są przecięte.
- Ostatniego kabla VIP-a nie wolno przeciąć, dopóki ktoś inny ma jeszcze kable.
- Po każdej pomyłce dobierzcie zdolność: potasujcie Z1, Z4 i Z7, wylosujcie jedną i wykonajcie ją. Zwarcie (Z7) kosztuje 1 życie.

### 110. Dwie czerwone żyły

*W rozdzielni biegną dwie czerwone żyły. Jeden zły ruch i w całym domu gasną światła.*

**Kable:** Cyfry 1–12, po 4 sztuki, 2 czerwone (między 3 a 4 i między 8 a 9). Bez żółtych.

- Zasady bez zmian, zmienia się tylko skład kabli.
- Czerwone leżą w dwóch miejscach, więc dwa razy częściej trafisz na zakazany kabel.

### 111. Krzywe znaczniki

*Ktoś majstrował przy znacznikach i nie wszystkie mówią prawdę. Po każdej wpadce znajdziecie jednak jakąś wskazówkę.*

**Kable:** Cyfry 1–12, po 4 sztuki, 2 żółte (między 5 a 6). Bez czerwonych. Talia zdolności: Z1 Podgląd, Z4 Latarka.

- Znacznik położony na starcie może pokazywać cyfrę swojego kabla albo cyfrę o 1 mniejszą lub o 1 większą (taką, która jest w grze). Tylko właściciel wie, czy znacznik kłamie.
- Znaczniki po pomyłkach i ze zdolności zawsze mówią prawdę.
- Wylosujcie VIP-a. Wygrywacie, gdy wszystkie jego kable są przecięte.
- Po każdej pomyłce dobierzcie zdolność: potasujcie Z1 i Z4, wylosujcie jedną i wykonajcie ją.

## Moduły nieprzetestowane

Silnik ich nie umie odtworzyć (albo odtwarza inaczej niż karta), więc żadna misja ich nie używa. Przed użyciem na prawdziwym stole trzeba je ocenić ręcznie albo dopisać do silnika.

| Moduł | Dlaczego bez testu |
|---|---|
| B1 Lustro z szumem, B2 Pamięć, B3 Linia awaryjna, B4 Zamiana miejsc | brak w `RulesDef` (inny układ widoczności, pamięć, koszt życia za zdanie, przesuwanie tacek) |
| D2 Kość gracza, D3 Podatek żetonów, D4 Wysypisko | brak w silniku |
| W1 Pusty kabel, W2 Żółte, W5 Mieszana para, W6 Co trzecia runda, W7 Ostatnie życie | silnik ma tylko wyzwalacze „po zamknięciu cyfry" (W3) i „po pomyłce" (W4) |
| Z5 Sonar, Z6 Czerwony alarm, Z9 Stoper, Z10 Cisza, Z12 Kolejny pusty | brak odpowiednika zdolności |
| Z11 Wymiana tacek | silnik ją ma (`swap_stands`), ale symulacja daje prawie 100% wygranych, co wygląda na artefakt bota, więc jej nie używamy |
| E1–E6 Narzędzia, F1–F3 Role | wyposażenie wybiera się przy zakładaniu pokoju, nie w danych misji; role nie istnieją |

Przetestowane, ale nieużyte w kampanii:

- **A1 Polowanie na czerwone**: wynik zależy od liczby graczy jak od nic innego (przy łagodnej wersji około 66% dla 2, 19% dla 3 i 8% dla 4 graczy).
- **A7 Limit tur**: stały limit akcji daje bardzo różne wyniki dla różnej liczby graczy (przy 24 akcjach około 49% dla 2 i 0,6% dla 4 graczy). Nie ma też sensu przy 18 akcjach i mniej.
- **D1 Kość wartości, D5 Zakład**: na zwykłym składzie kabli są za łatwe (około 75–90%), a po dołożeniu czerwonych kabli wynik mocno spada wraz z liczbą graczy (np. Zakład z dwoma czerwonymi: 81% dla 2 i 43% dla 5 graczy).
- **D6 Fitil**: w symulacji wynik jest identyczny jak bez niego (boty tną w prawie każdej rundzie), więc nic nie wnosi.
- **D8 Rosnąco**: bez własnego limitu błędów wygrywa 5–20%, a z limitem 8–9 wynik zależy mocno od liczby graczy.
- **B5 Fałszywy znacznik** jest w silniku ostrzejszy niż na karcie (tu każdy znacznik z początku gry może się mylić o 1, na karcie kłamie jeden gracz). Misja 111 używa wersji z silnika.

## Różnice między modelem a kartami

- Zdolność Z1 Podgląd: silnik losuje kabel, a gracz przy stole wybiera, na który zajrzeć. Prawdopodobnie to jest korzystniejsze dla graczy, więc wyniki misji z Z1 są raczej lekko zaniżone.
- Zdolność Z2 Darmowe cięcie: silnik daje jedno cięcie do wykonania przed dowolną późniejszą akcją, bez kosztu pomyłki. Na karcie jest „od razu".
- Zdolności losuje się z powtórzeniami (karta wraca do talii), dokładnie tak jak w symulacji.

## Pomysły na misje na dwa komplety gry (poza symulacją)

- **Dwie ekipy, jeden stół**: każda ekipa ma własny komplet kabli, ale pula żetonów jest wspólna i wspólny jest licznik błędów. Wygrywacie, gdy obie ekipy skończą.
- **Wymiana na środku**: przy zamknięciu cyfry ekipy zamieniają jedną tackę. Zmusza do rozmowy między ekipami.
- **Podwójny VIP**: po jednym VIP-ie w każdej ekipie, a ostatni kabel każdego z nich można przeciąć dopiero, gdy druga ekipa ma już puste tacki.
- **Wspólna bomba**: jedna bomba na dwa stoły, idzie do ekipy, która ostatnio przecięła cyfrę.
- **Kolekcja na czas**: obie ekipy zbierają pary z 12 cyfr, ale każda cyfra może trafić tylko do jednej ekipy.

## Jak odtworzyć wyniki

```sh
docker run --rm --name labtmp-christmas --user 1000:100 \
  -e CARGO_HOME=/work/.lab/cargo -e CARGO_TARGET_DIR=/work/.lab/target \
  -v "$PWD":/work -w /work rust:1-slim-bookworm \
  cargo run --release -q -p wire-coop --bin wire-sim -- \
  --missions-file crates/wire-coop/data/christmas-missions.json --compare --games 2000
```
