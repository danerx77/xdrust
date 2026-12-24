# AGENTS.md — XDelta Folder Patcher

> **ZASADA NR 1:** ten plik jest dokumentacją „żywą”. Każda zmiana w kodzie, strukturze plików, formacie patcha,
> kanałach IPC, opcjach lub skryptach `.bat` **musi** być od razu odzwierciedlona tutaj (sekcje poniżej + „Dziennik zmian”).
> Jeśli zmieniasz kod, a nie zmieniasz tego pliku — zadanie jest niedokończone.

Aktualna wersja: **1.12.1** (naprawa budowy Rust: brak `build/icon-128.png` – §19) · **wszystkie trzy wersje programu (Pełna, Lite, Lite Mini) mają teraz implementację w Rust** (`rust/`, §17) obok dotychczasowych (Electron/React i WinForms C# – zachowane) · silnik delt: **wbudowany VCDIFF (Rust)**, w wersjach Electron/C#: **xdelta 3.3.0** · format patcha: **`.xdp` v1–v5** (v4 = sumy dodatkowe; **v5 = `manifest.lock`** – opis oryginału dla 3. rodzaju patcha; pola `standalone`/`requiresOriginal` bez zmiany wersji) · plik wykonawczy: stopka **`XDPEXE01`** (samodzielny patcher z wbudowanym patchem); `XDPEXE03` (patch + opis oryginału) tylko do odczytu (zgodność wsteczna); `XDPEXE02` (dawny „klucz” 1.8–1.9) **wycofany** – §6b/§6c

---

## 1. Cel programu

Nowoczesne GUI do **masowego tworzenia i stosowania patchy xdelta dla całych folderów**
(np. poprawki do gier, tłumaczenia, mody) – z zachowaniem struktury folderów i podfolderów.
Inspiracja: [DeltaPatcher](https://github.com/marco-calautti/DeltaPatcher) (GUI do xdelta, ale tylko pojedyncze pliki)
oraz silnik [xdelta](https://github.com/jmacd/xdelta) (VCDIFF / RFC 3284). Ten projekt rozszerza ideę na **wiele plików naraz**.

### Trzy wersje programu (wybór w `build.bat`; obie Lite buduje też `build-lite.bat` – bez Node.js)

| Wersja | Technologia | Co potrafi | Rozmiar EXE |
|---|---|---|---|
| **Pełna** | Electron + React (katalog `electron/`, `src/`) | buduje **i** stosuje patche, podgląd dopasowania, filtry, log, zakładka „Sumy kontrolne” | duży (portable, ok. 100 MB) |
| **Lite** | WinForms C# (`lite/XdpLite.cs`), wbudowany `xdelta3.exe` | stosuje **i buduje** patche (okno „Buduj patch…”: foldery i pary plików, tryb „tylko zmodyfikowane pliki”, sumy), samodzielne `.exe`, „Sprawdź patch”, motyw jasny/ciemny | ok. 0,45 MB |
| **Lite Mini** (`/define:APPLY_ONLY`) | ten sam `lite/XdpLite.cs` | **tylko stosuje** patche `.xdp`/`.exe`, sprawdza integralność, zapisuje samodzielne `.exe`; **interfejs z samymi krótkimi napisami** (bez opisów i podpowiedzi) | ok. 0,42 MB |

**Wersje Rust (1.12.0) – te same trzy wersje, jeden kod (`rust/`, §17):**

| Wersja | Plik | Zakres | Silnik delt | Rozmiar (orientacyjnie) |
|---|---|---|---|---|
| **Pełna** | `xdp-full(.exe)` | Zastosuj + Buduj (z podglądem dopasowania, filtrami, zaznaczaniem plików) + Sumy kontrolne | wbudowany VCDIFF | kilka MB (egui, jeden plik) |
| **Lite** | `xdp-lite(.exe)` | Zastosuj + Buduj (bez podglądu), samodzielne `.exe`, „Sprawdź patch” | wbudowany VCDIFF | jw. |
| **Lite Mini** | `xdp-mini(.exe)` | tylko Zastosuj (+ „Sprawdź patch”, „Zapisz jako .exe…”), krótkie napisy | wbudowany VCDIFF | jw. |
| CLI | `xdp(.exe)` | `build`, `apply`, `inspect`, `verify`, `check`, `sum` | wbudowany VCDIFF | < 2 MB |

Wersje Rust nie wymagają `xdelta3.exe`, Node.js ani .NET; samodzielny patcher `.exe` = **sam uruchomiony program** + patch + stopka (stub = `std::env::current_exe`, albo mniejszy `xdp-mini` leżący obok / w `bin\`).

Obie wersje Lite mają **ikonę** (`lite/icon.ico` → `/win32icon` w pliku `.exe` + ikona obu okien: `AppIcon`) i **normalne okno wyboru folderu** Windows (`FolderPicker`, §8).

Pełna wersja ma trzy zakładki (Zastosuj, Buduj, Sumy kontrolne); dwie główne:

| Zakładka | Wejście | Wynik |
|---|---|---|
| **Zastosuj patch** | plik `.xdp` + folder główny (oryginał) + miejsce zapisu | zmodyfikowane pliki w tej samej strukturze folderów |
| **Buduj patch** | folder ze zmodyfikowanymi plikami + folder główny oryginału + **folder wyjściowy** | jeden plik `.xdp` zapisany w folderze wyjściowym |

### Kluczowe funkcje
> **Stan 1.10.0+ (ważniejszy od opisu poniżej, który powstał w 1.8–1.9):** **3. rodzaj patcha to „Oryginał inny + zmodyfikowane pliki”** – powstaje **tylko `.xdp`** (żadnego `.exe`):
> pełne kopie plików + opis DOWOLNEGO oryginału (plik / wiele plików / folder – „klucz”) w `manifest.lock` (format v5). Patch uruchomi się dopiero po wskazaniu zgodnego oryginału
> (porównanie sumą SHA-256 albo samym rozmiarem; §6c). Dawny „klucz `.exe`” (`XDPEXE02`, `makeKey`, `patch:makeKey`) został **usunięty w 1.10.0** – opisy „klucza” w tym pliku (§1 niżej, §6b, §8, §11 dla 1.8.0, §15) są historyczne.
> Pod polem „Oryginał” program pokazuje zgodność wskazanego oryginału z patchem (`apply:verifyOriginal`). W 1.11.0 doszła kompresja: poziom 0–9 i kompresja wtórna (`-S`) także w Lite; pełne kopie plików są pakowane deflate (poziom 0 = bez kompresji).
- **Samodzielny patcher `.exe` (1.4.0)**: plik `.exe` = program Lite + dopisany patch `.xdp` + stopka (§6a). Tworzy go pełna wersja (opcja „Utwórz też samodzielny plik .exe”
  przy budowie, przycisk „Zapisz jako .exe…” w zakładce „Zastosuj”) oraz sama Lite („Zapisz jako .exe…”). Uruchomiony `.exe` wczytuje wbudowany patch – użytkownik
  wskazuje tylko folder główny i miejsce zapisu. Pełna i Lite potrafią też *otworzyć* taki `.exe` w polu „Plik patcha” (patch jest wypakowywany do `%TEMP%`).
- **Para plików (1.4.0)**: w zakładce „Buduj patch” tryb „Para plików” – dwa pojedyncze pliki dowolnego typu (np. `1.txt` → `1.jpg`); dopasowanie wprost, bez względu na nazwę
  i rozszerzenie. W patchu `path` = nazwa oryginału, `outPath` = nazwa wyniku, więc po zastosowaniu (tryb „nowy folder”) powstaje plik o nowej nazwie. xdelta działa na bajtach –
  przy zupełnie różnych typach delta ma rozmiar ≈ pliku docelowego, ale działa i jest weryfikowana SHA-256.
- **Motyw jasny/ciemny w Lite (1.4.0)**: patrz §8.
- **Trzy rodzaje patcha w zakładce „Buduj” (1.8.0)** – karta **„Rodzaj patcha”**:
  1. **Delta – oryginał + zmodyfikowane pliki** (zwykły `.xdp` z deltami xdelta, wymaga oryginału przy stosowaniu),
  2. **Bez oryginału – same zmodyfikowane pliki** (`.xdp` z pełnymi kopiami; tryb „Bez oryginału”, bez oryginału i przy budowie, i przy stosowaniu),
  3. **Klucz `.exe` – plik wykonawczy (klucz uruchomienia patcha)**: obok `.xdp` powstaje mały program-klucz,
     który **nie zawiera żadnych danych patcha** (0 bajtów plików do wyciągnięcia – tylko opis JSON z nazwą/rozmiarem/SHA-256 wskazanego `.xdp`),
     czyli jest „kluczem do uruchomienia patcha”. Szczegóły: **§6b**. Klucz i `.xdp` muszą leżeć w tym samym folderze;
     po uruchomieniu (dwuklik lub otwarcie w polu „Plik patcha”) program zachowuje się dokładnie jak przy zwykłym patchu
     (oryginał + zmodyfikowane pliki), bo po prostu stosuje ten sam plik `.xdp`.
- **Oryginał = folder LUB pojedynczy plik (1.9.0)** – przy stosowaniu **każdego z trzech rodzajów patcha** (zwykły `.xdp`, samodzielny `.exe` z patchem w środku,
  klucz `.exe`) pole „Oryginał” przyjmuje **folder** (skan podfolderów, dopasowanie po strukturze – jak dotąd) albo **jeden plik**. Pełna wersja: pole z przyciskami
  „Folder…” i „Plik…” (`PathPicker kind="any"`, drag & drop obu rodzajów); Lite/Mini: przyciski „Folder…” i „Plik…” (`bRoot`/`bRootFile`), upuszczenie pliku innego niż
  `.xdp`/`.exe` do pustego pola oryginału. Zasady dopasowania pliku do wpisu patcha – **§7 (Zastosuj patch, pkt 0)**. W trybie „w miejscu” plik jest nadpisywany
  (kopia w `_xdp_backup` **obok pliku**); w trybie „nowy folder” wynik trafia do folderu wyjściowego (ochrona przed nadpisaniem oryginału – §7).
  W zakładce „Buduj” tryb „Bez oryginału” przyjmuje folder **albo plik** (`kind="any"`); „Para plików” i „Foldery” – bez zmian.
- Przeciąganie folderów/plików (drag & drop) lub wybór dialogiem albo wklejenie ścieżki.
- **Automatyczne odnajdywanie oryginałów** po nazwie i strukturze folderów (patrz §5) – także gdy folder zmodyfikowany ma inny
  poziom zagnieżdżenia niż oryginał.
- Weryfikacja SHA-256 pliku źródłowego przed i wyniku po patchowaniu; wykrywanie „już załatane” i „zła wersja pliku”.
- Tryby zapisu: **nowy folder** (struktura zachowana) albo **w miejscu** (z kopią zapasową w `_xdp_backup/<data>`).
- Nowe pliki (bez odpowiednika w oryginale) trafiają do patcha w całości.
- **Pliki bez zmian** (identyczne z oryginałem, SHA-256): wykrywane już w podglądzie (osobny filtr/licznik „Bez zmian”),
  po budowie widoczna **lista tych plików**; checkbox **„Dołącz pliki bez zmian”** dodaje je do patcha jako pełne kopie
  (wpis `add` + `identical:true`). Pojedyncze pliki można zaznaczać/odznaczać w tabeli.
- **Folder główny w patchu**: checkbox **„Dołącz wskazany folder główny”** zapisuje w patchu nazwę wskazanego folderu ze zmodyfikowanymi
  plikami (`rootFolder`). Przy stosowaniu w trybie „nowy folder” wynik trafia do `<wyjście>/<rootFolder>/…`
  (checkbox „Odtwórz folder główny z patcha” pozwala to wyłączyć).
- **Struktura folderu zmodyfikowanego (v3, `outPath`)**: w patchu zapisywana jest dla każdego pliku jego ścieżka z folderu zmodyfikowanego
  (np. `romfs/bin/appli/x.arc`, `exefs/main.npdm`) – osobno od ścieżki **oryginału** (`path`), która służy tylko do znalezienia pliku źródłowego.
  Dzięki temu po zastosowaniu patcha w trybie „nowy folder” powstaje **dokładnie ta sama struktura** (`romfs/` + `exefs/`), a nie `bin/` + `exefs/`
  (wcześniej prefiks, który odpowiadał „korzeniowi” oryginału – np. `romfs/` – był gubiony). Przełączniki: „Zachowaj strukturę folderu zmodyfikowanego”
  (budowa, domyślnie włączone) i „Odtwórz strukturę folderu z patcha” (stosowanie).
- **Folder wyjściowy patcha** (zakładka „Buduj”): wybór **folderu** (`PathPicker`) + osobne pole **nazwy pliku** (`.xdp` dopisywane automatycznie)
  + przycisk **„Zapisz jako…”** (standardowe okno zapisu: folder i nazwa naraz). Po kliknięciu „Buduj” nie ma dodatkowego okna zapisu.
- **„Wyczyść wszystko”** (obie zakładki, na górze lewej kolumny): zeruje wskazane ścieżki, nazwę/opis, podgląd, wynik, postęp i dziennik
  (`useJob.reset()`); unieważnia też trwającą analizę (`seq.current++`). W Lite – przycisk obok „Anuluj”.
- Postęp, anulowanie, dziennik zdarzeń, odznaczanie pojedynczych plików przed budową patcha.
- Opcje xdelta: poziom kompresji 0–9, kompresja wtórna, okno źródła `-B` (duże pliki), Adler32.

---

## 2. Struktura repozytorium

```
.
├── AGENTS.md                 ← ten plik (dokumentacja, MUSI być aktualizowana)
│                               (od 1.12.0 repozytorium `danerx77/xdrust`: ten projekt leży w `1/xdelta-patcher/`, a `1/` zawiera też cienką aplikację Next.js; starsza wersja bez Rust: `danerx77/xd` → `14/`; w piaskownicy webowej korzeń projektu = korzeń piaskownicy, patrz §14)
├── build.bat                 ← menu: [1] pełna (Electron) / [2] Lite / [3] Lite Mini / [4] wszystkie → release\
│                               (też: build.bat full | lite | mini | all); odporny na błędy – patrz §3
├── build-rust.bat            ← (1.12.0) WERSJE RUST: full | lite | mini | all | test → release\XDelta-*-Rust.exe + xdp-<wersja>.exe (+ kopie wzorców do bin\xdp-mini.exe / xdp-lite.exe); wymaga tylko Rust (cargo)
├── run-rust.bat              ← (1.12.0) uruchamia wersję Rust ze źródeł: run-rust.bat [full|lite|mini]
├── rust/                     ← (1.12.0) PORT WSZYSTKICH TRZECH WERSJI DO RUST – patrz §17 (Cargo.toml, build.rs, app.rc, assets/, src/, tests/, examples/)
│   └── assets/               ← (1.12.1) icon-128.png (ikona okna) + icon.ico (ikona .exe) – crate Rust jest SAMOWYSTARCZALNY (nie zależy od `build/` ani `lite/`); build.rs i tak działa bez nich
├── build-lite.bat            ← SAME wersje Lite, bez Node.js (woła scripts\build-lite.ps1): lite | mini | both → release\XDelta-Patcher-Lite-<wersja>.exe / XDelta-Patcher-Mini-<wersja>.exe
├── run.bat                   ← uruchamia pełny program ze źródeł (run.bat rebuild = wymuś przebudowę UI)
├── electron-builder.yml      ← konfiguracja pakowania pełnego EXE (package.json nie jest ręcznie edytowany)
├── index.html                ← wejście Vite (tytuł: XDelta Folder Patcher)
├── package.json / lock       ← zależności (electron, electron-builder – dev; yazl, yauzl – runtime)
├── vite.config.ts            ← Vite + React + Tailwind 4 + vite-plugin-singlefile (NIE edytować)
├── bin/                      ← (poza gitem) xdelta3.exe 3.3.0 + xdelta3.version – pobiera scripts/get-xdelta.cjs
├── build/
│   ├── icon-128.png          ← (1.12.0) ikona okna wersji Rust – od 1.12.1 kopia w `rust/assets/`; `rust/build.rs` kopiuje ją do OUT_DIR (brak pliku nie psuje kompilacji)
│   └── icon.png              ← ikona aplikacji 1024×1024 (pełna wersja)
├── scripts/
│   ├── get-xdelta.cjs        ← pobiera xdelta3.exe z github.com/jmacd/xdelta (v3.3.0, windows-x86_64) do bin/ (pełna wersja, Node)
│   ├── build-lite.ps1        ← budowa Lite/Mini bez Node.js (`-Variant lite|mini|both|stub`): wersja z package.json, pobranie xdelta3.exe, `Ensure-Icon` (generuje lite\icon.ico z build\icon.png, gdy brak),
│   │                           csc.exe (Mini = `/define:APPLY_ONLY`, ikona `/win32icon:lite\icon.ico`) → release\ + kopie do bin\XdpLite.exe / bin\XdpApply.exe (wzorce patcherów .exe) (ASCII, ścieżki względne)
│   ├── selftest.cjs          ← test rdzenia bez Electrona (+ para plików, samodzielny .exe, lint skryptów .bat/.ps1): node scripts/selftest.cjs
│   └── litetest/             ← testy Lite pod .NET 8 (Linux/macOS/Windows): run.sh (silnik), compile.sh (1.9.0: kompilacja CAŁEGO XdpLite.cs w C# 5, Lite + Mini), gen.cjs (fixture z patchem z Node), Test.cs, Shim.cs
├── lite/                     ← WERSJA MINIMALISTYCZNA (tylko stosowanie patchy)
│   ├── XdpLite.cs            ← jeden plik C# 5: Engine (logika, odpowiednik electron/core/apply+match+patchfile+exe+checksum) + WinForms UI (motyw jasny/ciemny, FolderPicker, AppIcon); `#if APPLY_ONLY` = Mini
│   └── icon.ico              ← ikona EXE i okien Lite/Mini (7 rozmiarów 16–256 px, przezroczyste rogi; z build\icon.png). `build-lite.ps1` wstawia ją przez /win32icon
├── electron/                 ← część desktopowa pełnej wersji (CommonJS, .cjs bo package.json ma "type":"module")
│   ├── main.cjs              ← okno, dialogi, IPC, jedno zadanie naraz, ustawienia (userData/settings.json)
│   ├── preload.cjs           ← contextBridge: window.xdp { call, on, getPathForFile }
│   └── core/                 ← logika patchowania (bez zależności od Electrona)
│       ├── index.cjs         ← publiczne API rdzenia
│       ├── util.cjs          ← skan folderów, SHA-256, ignorowanie, safeJoin, ścieżki ASCII dla xdelta, anulowanie
│       ├── xdelta.cjs        ← lokalizacja i uruchamianie xdelta3 (encode/decode przez stdin/stdout, flaga -a dla ≥ 3.3)
│       ├── match.cjs         ← dopasowywanie plików po strukturze folderów (+ „głosowanie” przesunięcia prefiksu)
│       ├── checksum.cjs      ← (1.5.0) sumy CRC-32/MD5/SHA-1/SHA-256/SHA-512 w jednym przebiegu, listy sum, weryfikacja
│       ├── patchfile.cjs     ← format .xdp (ZIP store + manifest.json): zapis i odczyt
│       ├── build.cjs         ← analiza (+ wykrywanie plików bez zmian, tryb pary plików) + budowanie patcha (+ opcjonalny .exe)
│       ├── lock.cjs          ← (1.10.0) opis oryginału dla 3. rodzaju patcha: `scan` (folder/plik → lista rozmiarów i SHA-256), `verify` (porównanie z oryginałem wskazanym przy stosowaniu), `describe`
│       ├── exe.cjs           ← samodzielny patcher .exe: stopka `XDPEXE01`, `makeExe`, `extractPayload`, `findStub` (wzorzec XdpLite.exe)
│       └── apply.cjs         ← inspekcja, analiza i stosowanie patcha
└── src/                      ← interfejs React + Tailwind (pełna wersja)
    ├── main.tsx, index.css
    ├── App.tsx               ← nagłówek, zakładki, status xdelta, ładowanie ustawień
    ├── tabs/
    │   ├── ApplyTab.tsx      ← zakładka „Zastosuj patch”
    │   ├── ChecksumTab.tsx   ← (1.5.0) zakładka „Sumy kontrolne”
    │   └── BuildTab.tsx      ← zakładka „Buduj patch” (foldery, folder wyjściowy, „Zawartość patcha”, lista plików bez zmian)
    ├── components/
    │   ├── ui.tsx            ← Card, Button, Badge, Switch, Checkbox, ProgressBar, Stat, Select
    │   ├── PathPicker.tsx    ← pole wyboru ścieżki z drag&drop
    │   ├── FileTable.tsx     ← tabela z wyszukiwaniem, filtrami statusów, zaznaczaniem i „pokaż więcej”
    │   ├── ProgressPanel.tsx ← panel postępu (+ Anuluj) i dziennik zdarzeń
    │   └── BuildOptionsPanel.tsx ← opcje xdelta / dopasowania / ignorowania (+ domyślne wartości BuildOptions)
    ├── lib/
    │   ├── types.ts          ← wszystkie typy (kontrakt UI ↔ backend)
    │   ├── bridge.ts         ← typowane API do backendu (window.xdp albo mock)
    │   ├── mock.ts           ← atrapa backendu dla podglądu w przeglądarce (dane demo)
    │   ├── useJob.ts         ← hook: postęp, log, flaga „w toku” dla jednego zadania
    │   └── format.ts         ← formatowanie rozmiarów, czasu, ścieżek
    └── utils/cn.ts
```

---

## 3. Budowanie i uruchamianie

### Wymagania
Windows 10/11 x64, [Node.js LTS](https://nodejs.org/) (≥ 18), dostęp do internetu przy pierwszym uruchomieniu
(npm + pobranie Electrona i xdelta3.exe). **Wersja Lite nie wymaga Node.js ani npm**: kompiluje ją `csc.exe`, który jest częścią Windowsa
(.NET Framework 4.x), a `xdelta3.exe` pobiera PowerShell (`scripts\build-lite.ps1`, wbudowany w Windows 10/11) – nic więcej nie trzeba instalować.
xdelta 3.3.0 wymaga Windows 8 lub nowszego.

### `build.bat` – budowa EXE (wybór wersji)
`build.bat` bez argumentu pokazuje menu; można też podać argument `full`, `lite`, `mini` albo `all`.

| Wybór | Kroki | Wynik w `release\` |
|---|---|---|
| **1 / full** – pełna | `npm install` → `get-xdelta.cjs` → `npm run build` (Vite → `dist/index.html`, singlefile) → **budowa Mini do `bin\\XdpApply.exe`** (wzorzec patcherów .exe; błąd nie przerywa) → `electron-builder --win --x64` | `XDelta-Folder-Patcher-<wersja>-portable.exe` |
| **2 / lite** – Lite | **bez Node.js:** `scripts\\build-lite.ps1 -Variant lite` → wersja z `package.json` → pobranie `xdelta3.exe` (jeśli brak w `bin\\`) → `Ensure-Icon` → `csc.exe` (`lite\\XdpLite.cs`, `xdelta3.exe` jako zasób, `/win32icon`) | `XDelta-Patcher-Lite-<wersja>.exe` (< 1 MB) |
| **3 / mini** – Lite Mini | jak wyżej z `-Variant mini` (`/define:APPLY_ONLY`) | `XDelta-Patcher-Mini-<wersja>.exe` (< 1 MB) |
| **4 / all** | wszystkie ścieżki po kolei | trzy pliki |

`xdelta3.exe` (oraz opcjonalnie `XdpLite.exe`) jest w wersji pełnej dołączany jako `extraResources` (`resources\bin\…`, filtr w `electron-builder.yml` – brak `XdpLite.exe` nie jest błędem) – poza archiwum asar;
w wersji Lite jest **zasobem osadzonym w EXE** (rozpakowywany do `%TEMP%\XDeltaPatcherLite-<wersja>\`).
Wersja programu pochodzi z `package.json` (zmiana przez `npm version`). `build-lite.ps1` generuje `lite\obj\AssemblyInfo.g.cs`.
**Zasady pisania `build.bat` (naprawa 1.2.0 – „Lite zamyka okno po błędzie”):**
- Przyczyna: komunikat z nawiasem `)` wewnątrz bloku `if ( … )` kończył blok → błąd składni cmd → okno zamykało się bez `pause`.
  Dlatego **nie używamy bloków `if (…)` z tekstem zawierającym nawiasy** – tylko `goto` + etykiety i jednowierszowe `if … goto`.
- Każda ścieżka błędu kończy się na `:fail` (komunikat + `pause`), a sukces na `:done` (`pause`). Wersja Lite kompiluje `csc.exe` z przekierowaniem
  do `lite\obj\csc.log`; przy błędzie log jest wypisywany na ekran.
- Po dwukliku (wykrywanie przez `%cmdcmdline%`) skrypt uruchamia się ponownie w `cmd /k` (zmienna `XDP_KEEP`), więc okno nigdy nie zniknie samo –
  nawet przy nieprzewidzianym błędzie składni.
- Komunikaty bez polskich znaków i bez nawiasów; plik zapisany z CRLF.
- **Naprawa 1.3.0 – `find: '/i': No such file or directory`:** wykrywanie dwukliku używało `find`, a gdy w `PATH` jest Git/MSYS, wygrywa uniksowy `find`.
  Teraz zawsze `"%SystemRoot%\System32\find.exe"`. **Nigdy nie wołamy narzędzi systemowych (find, sort, more…) bez pełnej ścieżki.**
- **Naprawa 1.3.0 – `error CS1566: Błąd podczas odczytu pliku zasobów „…\xdelta3.exe,xdelta3.exe”`:** argument `/resource:"bin\xdelta3.exe,xdelta3.exe"` miał
  cudzysłów wokół **całości**, więc `csc` nie rozdzielał go po przecinku i szukał pliku o nazwie z przecinkiem. Poprawna postać to
  `/resource:bin\xdelta3.exe,xdelta3.exe` (ścieżka względna bez spacji – bez cudzysłowów) albo `/resource:"ścieżka ze spacjami",nazwa` (cudzysłów tylko wokół ścieżki).
  Budowa Lite jest teraz w `scripts\build-lite.ps1` (PowerShell przekazuje tablicę argumentów, bez problemów z cudzysłowami); `selftest.cjs` pilnuje, żeby błąd nie wrócił.

### `build-lite.bat` – same wersje Lite (bez Node.js)
`build-lite.bat [lite|mini|both]` (bez argumentu – menu). Dwuklik → `scripts\build-lite.ps1 -Variant …` → `release\XDelta-Patcher-Lite-<wersja>.exe` i/lub `release\XDelta-Patcher-Mini-<wersja>.exe`. Kroki: wersja z `package.json` (`ConvertFrom-Json`) → `bin\xdelta3.exe` (pobranie z GitHuba
przez .NET `WebClient` + `ZipFile`, TLS 1.2; gdy pobranie się nie uda, a plik już jest – używa istniejącego) → szukanie `csc.exe` (`Framework64`, potem `Framework`) →
`Ensure-Icon` (gdy brak `lite\icon.ico`, generuje go z `build\icon.png` przez `System.Drawing`) → `AssemblyInfo.<wariant>.g.cs` → kompilacja → log w `lite\obj\csc.log` (przy błędzie wypisywany na ekran). Okno zawsze kończy się `pause`.
Plik `.ps1` ma być **czystym ASCII** (PowerShell 5.1 czyta pliki bez BOM jako ANSI).

Gdyby electron-builder zgłosił błąd „symbolic link”: włącz *Tryb dewelopera* w Windows lub uruchom jako Administrator.

### `build-rust.bat` – wersje Rust (1.12.0)
`build-rust.bat [full|lite|mini|all|test]` (bez argumentu = `all`), dwuklik OK (ponowne uruchomienie w `cmd /k`, zawsze `pause`). Wymaga **tylko Rust** ([rustup.rs](https://rustup.rs); na Windows – Visual Studio Build Tools z C++);
**nie** potrzebuje Node.js, .NET ani `xdelta3.exe` (silnik delt jest wbudowany). Kroki: wersja z `package.json` (PowerShell `ConvertFrom-Json`) → `cargo build --release` (`--bin xdp-full|xdp-lite|xdp-mini` albo `--bins`)
→ kopie do `release\XDelta-Folder-Patcher-<wersja>-Rust.exe` (Pełna), `XDelta-Patcher-Lite-<wersja>-Rust.exe`, `XDelta-Patcher-Mini-<wersja>-Rust.exe`, `xdp-<wersja>.exe` (wiersz poleceń) oraz wzorce
`bin\xdp-mini.exe` / `bin\xdp-lite.exe` (szukane przez `exe::find_stub`). `test` = `cargo test --release --no-default-features`. `build.bat` ma tryb **`rust`** (menu `[5]`, wołający `build-rust.bat all`).
Skrypty podlegają tym samym zasadom co `build.bat` (ASCII, CRLF, `goto` zamiast bloków `if (…)`, pełna ścieżka do `find.exe`) – pilnuje tego `scripts/selftest.cjs`.
`run-rust.bat [full|lite|mini]` = `cargo run --release --bin xdp-<wersja>`. **Test bez Windows:** `cd rust && cargo test --no-default-features` (testy rdzenia i całych przepływów – §17).

### `run.bat` – uruchomienie pełnego programu ze źródeł
1. sprawdza Node.js, 2. `npm install` jeśli brak `node_modules\electron`, 3. `get-xdelta.cjs` (sam pomija pobieranie, gdy `bin\xdelta3.exe`
ma wersję 3.3.0), 4. buduje interfejs (`npm run build`) jeśli brak `dist\index.html` (lub argument `rebuild`), 5. `electron electron\main.cjs`.

### Test rdzenia (bez GUI)
`node scripts/selftest.cjs` (wymaga xdelta3 w `bin/`, w PATH albo `XDELTA3_PATH=/ścieżka/do/xdelta3`).
Testuje: **tryb pary plików (`1.txt` → `1.jpg`, błąd przy pliku+folderze), samodzielny `.exe` (układ bajtów, `readFooter`, `extractPayload`, ponowne użycie `.exe` jako stuba)**, dopasowanie po przesuniętej strukturze, budowę, stosowanie (nowy folder / w miejscu), kopię zapasową,
wykrycie „już załatane” i „zła wersja”, **wykrywanie plików bez zmian, ich dołączanie do patcha, folder główny (v2), zgodność wsteczną (v1)**
oraz **strukturę folderu zmodyfikowanego (v3): scenariusz `romfs/` + `exefs/` przy oryginale będącym zawartością `romfs`** (wynik ma `romfs/…` i `exefs/…`,
nie ma `bin/` obok `exefs/`; tryb „w miejscu” ignoruje strukturę; `useLayout:false` i `keepLayout:false` zachowują stare działanie).
`XDP_FORCE_ASCII=1` symuluje ścieżki ASCII-safe z Windows.

> **1.9.0:** `selftest.cjs` ma sekcję „oryginał jako pojedynczy plik”: `analyze` (`rootIsFile`, dopasowanie wpisu, pozostałe delty = „brak źródła”), stosowanie pliku przez **`.xdp`, klucz `.exe` i samodzielny `.exe`**
> (bajt-w-bajt), plik o **innej nazwie** (dopasowanie po SHA-256), tryb **„w miejscu”** + kopia `_xdp_backup` obok pliku, **ochrona przed nadpisaniem oryginału**, obcy plik (brak dopasowania), **para plików**
> `1.txt → 1.jpg` na pliku o dowolnej nazwie i regresję „folder jako oryginał”; plus kontrole `XdpLite.cs` (naprawy CS0120/CS1503, `MatchSingleFile`, przycisk „Plik…”).
>
> **1.8.0:** `selftest.cjs` sprawdza też **3. rodzaj patcha** – sekcja „klucz uruchomienia patcha”: układ bajtów (stub + opis + stopka), znacznik `XDPEXE02`, brak danych patcha w kluczu (< 1 kB opisu), `resolveKey` (znalezienie `.xdp` obok + odrzucenie niezgodnego pliku po rozmiarze/SHA-256), `inspect`/`verifyPatch`/`patchHashes` przez klucz, stosowanie przez klucz (jak zwykły `.xdp`), `build.run(makeKey)` oraz odrzucenie klucza przez `makeExe` i `extractPayload`.

### Test wersji Lite
> **1.9.0 – `bash scripts/litetest/compile.sh`** kompiluje **cały** `lite/XdpLite.cs` (z WinForms) w obu wariantach (Lite i Mini `-p:DefineConstants=APPLY_ONLY`) jako `net8.0-windows`
> + `EnableWindowsTargeting` + `LangVersion=5` + `Shim.cs`. Skrypt odtwarza dokładnie te błędy, które zgłosił `csc.exe` użytkownika (`CS1502/CS1503` w `ReadKey`, `CS0120` w `MakeKey`),
> więc **każda zmiana w `XdpLite.cs` musi go przejść** (woła go też `run.sh`). `run.sh` ma sekcję „oryginał = pojedynczy PLIK” (`.xdp`, klucz `.exe`, samodzielny `.exe`, „w miejscu” + kopia, plik o innej nazwie).
(1.7.0: dodatkowo cały `XdpLite.cs` z WinForms kompiluje się w obu wariantach: `dotnet build` projektu `net8.0-windows` + `EnableWindowsTargeting` + `LangVersion=5` + `Shim.cs`, z `-p:DefineConstants=APPLY_ONLY` dla Mini.)
`bash scripts/litetest/run.sh` (potrzebny .NET 8 SDK + `xdelta3` w PATH albo `XDELTA3_PATH`): wycina z `lite/XdpLite.cs` część `Engine` (do znacznika `interfejs ───`),
kompiluje ją pod .NET 8 w trybie `LangVersion=5` (to samo ograniczenie, co `csc.exe` z .NET Framework), buduje patch rdzeniem Node (`gen.cjs`: `romfs` + `exefs`,
plik bez zmian, nazwa spoza ASCII) i sprawdza bajt-w-bajt: nowy folder (+ struktura v3), w miejscu + kopia zapasowa, folder wyjściowy wewnątrz głównego (2 uruchomienia) oraz **zgodność stopki `.exe` Node ↔ Lite** (`--selfcheck` w `Test.cs`: Lite czyta `.exe` zrobiony przez Node i robi własny, który czyta Node). Test działa też ze starszym xdelta (3.1.0) – Lite dodaje `-a` tylko dla ≥ 3.3.
**Cały plik `XdpLite.cs` (z WinForms) można sprawdzić pod Linuksem**: projekt `net8.0-windows` z `EnableWindowsTargeting=true`, `LangVersion=5` i `Shim.cs`
zamiast `System.Web.Extensions` (`dotnet build` kończy się bez błędów i ostrzeżeń). Na Windows dodatkowo: `build-lite.bat` i zastosowanie patcha zbudowanego pełną wersją.

### Podgląd UI w przeglądarce
`npm run dev` / `npm run build` – bez Electrona `window.xdp` nie istnieje, więc `bridge.ts` używa `mock.ts`
(dane demonstracyjne + baner „Podgląd w przeglądarce”).

---

## 4. Architektura (pełna wersja)

```
React UI (src/)  ──bridge.ts──►  window.xdp (preload.cjs)  ──IPC──►  main.cjs  ──►  electron/core/*  ──spawn──►  xdelta3(.exe)
```

- **Izolacja:** `contextIsolation: true`, `sandbox: true`, `nodeIntegration: false`. Renderer ma dostęp tylko do białej listy
  kanałów z `preload.cjs`.
- **Koperta odpowiedzi:** każdy handler IPC zwraca `{ ok:true, data }` albo `{ ok:false, error, cancelled }`;
  `bridge.ts` zamienia to na wyjątek `BridgeError`.
- **Jedno zadanie naraz:** `runJob()` w `main.cjs` (analiza / budowa / stosowanie). Zdarzenia `job:progress` i `job:log`
  wysyłane są do okna; `job:cancel` ustawia flagę w kontekście i zabija proces xdelta3.
- **Ustawienia:** `userData/settings.json` (ostatnie foldery, folder wyjściowy patcha, opcje, tryb zapisu).

### Kanały IPC (`electron/preload.cjs` ↔ `main.cjs`)
| Kanał | Opis |
|---|---|
| `app:info`, `xdelta:info` | wersja aplikacji; ścieżka i wersja xdelta3 |
| `settings:get`, `settings:set` | ustawienia trwałe |
| `dialog:file`, `dialog:saveExe` | (1.4.0) wybór dowolnego pliku (tryb pary plików) / okno „Zapisz samodzielny patcher jako…” |
| `exe:stub`, `patch:makeExe` | (1.4.0) `exe:stub` → `{ok,path|error}` (czy jest wzorzec `XdpLite.exe`); `patch:makeExe` `{patchFile,outFile}` → `{outFile,size,stub,stubSize,patchSize}` |
| ~~`patch:makeKey`~~ | **(usunięty w 1.10.0)** dawny „klucz” `XDPEXE02`; dawny opis: (1.8.0) **klucz uruchomienia patcha**: `{patchFile,outFile}` → `{outFile,size,stub,stubSize,keySize,descriptor}` – plik `.exe` **bez danych patcha** (tylko opis JSON wskazujący `.xdp` obok); źródłem musi być `.xdp`, nie `.exe` |
| `dialog:folder`, `dialog:openPatch`, `dialog:savePatch` | systemowe okna wyboru (`dialog:savePatch` = przycisk „Zapisz jako…” w zakładce „Buduj”: zwraca pełną ścieżkę, UI rozdziela ją na folder + nazwę) |
| `fs:stat` | sprawdzenie, czy upuszczona ścieżka to plik/folder |
| `shell:open`, `shell:show` | otwórz folder / pokaż plik w eksploratorze |
| `build:analyze`, `build:run` | analiza dopasowania (+ flaga `identical`) / budowa patcha |
| `apply:inspect`, `apply:analyze`, `apply:run` | informacje o patchu / analiza / stosowanie |
| `apply:verifyOriginal` | (1.10.0) zgodność wskazanego oryginału (folder/plik) z patchem – pokazywana POD polem „Oryginał”: `{kind:'lock'\|'delta'\|'none', ok, state, message, total, checked, verified, already, wrong, missing, problems[]}` |
| `patch:verify`, `patch:hashes`, `patch:extract` | (1.5.0+) integralność patcha bez oryginałów / sumy `.xdp` (i wbudowanego patcha `.exe`) / wypakowanie patcha z `.exe` |
| `checksum:compute`, `checksum:verify`, `checksum:verifyList`, `checksum:saveList`, `checksum:detect`, `dialog:saveList`, `dialog:openList`, `dialog:saveXdp` | (1.5.0) zakładka „Sumy kontrolne” |
| `job:cancel` | anulowanie bieżącego zadania |
| zdarzenia `job:progress`, `job:log` | postęp `{stage,label,file,fileIndex,fileCount,fileFrac,overall}` i log `{level,message,time}` |

Żądania:
- `build:analyze` / `build:run`: `{ modifiedDir, originalDir, options, [outFile, name, description, excluded[]] }`;
  `options` = `{ level, secondary, checksum, srcWindowMB, allowSuffix, includeIdentical, includeRootFolder, keepLayout, makeExe, makeLocked, lockMethod, standalone, checksums[], writeChecksumFile, ignore }` (od 1.10.0 `makeLocked`/`lockMethod` zamiast dawnego `makeKey`; `makeLocked` wymusza `standalone` i `keepLayout`, wyłącza `makeExe`).
  **Tryb pary plików:** gdy `modifiedDir` i `originalDir` są *plikami*, analiza zwraca `pair:true` i jeden wiersz (`status:'exact'`, `renamed` gdy nazwy się różnią); plik + folder = błąd.
  Wynik budowy zawiera `pair`, a przy `makeExe` także `exeFile` albo `exeError` (brak stuba nie unieważnia patcha `.xdp`).
  `outFile` składa UI z **folderu wyjściowego** + **nazwy pliku** (pole w kroku 3; puste = nazwa folderu ze zmianami).
- `apply:inspect/analyze/run` przyjmują też `patchFile` wskazujący **`.exe` z wbudowanym patchem** (`main.cjs → resolvePatch` wypakowuje go do `%TEMP%\xdp-embedded-<hash>.xdp`).
- `apply:run`: `{ patchFile, rootDir, mode:'folder'|'inplace', outDir, backup, force, useRootFolder, useLayout }`. **(1.9.0) `rootDir` może wskazywać FOLDER albo POJEDYNCZY PLIK** (`apply.resolveRoot`); `apply:analyze` i `apply:run` zwracają `rootIsFile`.
- `apply:inspect` zwraca m.in. `hasLayout` (patch v3 z `outPath`) i `layoutTop` (foldery najwyższego poziomu, np. `["exefs","romfs"]`).

### Wywołanie xdelta (`core/xdelta.cjs`)
- encode: `xdelta3 -e -c -f [-a] -<0..9> [-n] [-S <sec>] [-B <bajty>] -s <źródło>`  (wejście: stdin = plik nowy, wyjście: stdout = delta)
- decode: `xdelta3 -d -c -f [-a] [-S …] [-B <bajty>] -s <źródło>`  (wejście: stdin = delta ze strumienia ZIP, wyjście: stdout = wynik)
- **xdelta ≥ 3.3.0 – „armor”:** od 3.3.0 xdelta domyślnie liczy BLAKE3 całego pliku i wymaga, by wejście było *seekable*
  (inaczej: `armor requires a seekable target: /dev/stdin`). Ponieważ dane idą strumieniami, program dodaje **`-a`**
  (wyłączenie armor) gdy wersja ≥ 3.3 (`xdelta.supportsNoArmor`). Spójność danych zapewnia i tak SHA-256 w manifeście.
  Starsze wersje xdelta nie znają `-a`, więc nie jest wtedy dodawane.
- Dane idą **strumieniami** (stdin/stdout): mamy postęp w bajtach, zero plików tymczasowych dla wejścia i brak problemów
  ze znakami narodowymi w ścieżkach `xdelta3.exe`. Jedyna ścieżka podawana jako argument to źródło `-s`;
  jeśli zawiera znaki spoza ASCII (Windows), tworzony jest twardy link (albo kopia) w folderze ASCII (`util.prepareSource`) –
  xdelta 3.2.1+ obsługuje Unicode, ale obejście zostaje jako zabezpieczenie.
- Wynik jest hashowany SHA-256 „w locie” (Transform na stdout) i porównywany z manifestem.
- Przy dekodowaniu `-B` ≥ wartości użytej przy budowie (zapisanej w manifeście, min. 64 MB) – wymóg xdelta.
- Binarka jest szukana: `XDELTA3_PATH` → `resources/bin/` → `<projekt>/bin/` → `cwd/bin/` → PATH.

---

## 5. Dopasowywanie plików po strukturze (`core/match.cjs`, odpowiednik w `lite/XdpLite.cs` → `Engine.Plan`)

Dla pliku o ścieżce względnej `A` szukamy w drugim drzewie pliku o tej samej nazwie (bez rozróżniania wielkości liter)
i **najdłuższym wspólnym „ogonie” ścieżki** (liczonym w segmentach):

```
zmodyfikowany: MojeZmiany/Gra/data/maps/level1.bin
oryginał:      data/maps/level1.bin                 → wspólny ogon = 3 segmenty → dopasowanie „po strukturze”
```

Statusy: `exact` (identyczna ścieżka), `suffix` (dopasowanie po ogonie), `ambiguous` (kilku równorzędnych kandydatów),
`new` / `missing` (brak odpowiednika). Flaga `weak` = dopasowano wyłącznie po nazwie pliku (1 segment) – UI ostrzega.

Rozstrzyganie niejednoznaczności: każde jednoznaczne dopasowanie „głosuje” na przesunięcie prefiksów
`(prefiks_A → prefiks_B)`; przy remisie wygrywa kandydat z największą liczbą głosów. Najczęstsze przesunięcie służy też do ustalenia
ścieżki **nowych plików** (`mapPath`). Opcja „Inteligentne dopasowanie po strukturze” (`allowSuffix`) wyłącza tryb `suffix`
(zostaje tylko identyczna ścieżka). Foldery `.xdp-work-*`, `.xdp-ascii`, `_xdp_backup` oraz `Thumbs.db`, `desktop.ini`, `.DS_Store`
są domyślnie ignorowane.

- **Budowa:** A = plik zmodyfikowany, drzewo = oryginał. W patchu zapisywana jest ścieżka **oryginału** (`storePath`).
- **Stosowanie:** A = ścieżka z patcha, drzewo = folder główny wskazany przez użytkownika. Plik wynikowy trafia pod ścieżkę
  **znalezioną w folderze głównym** (`outRel`) – dzięki temu struktura odpowiada folderowi użytkownika.
  Dopasowywane są wpisy `delta` **oraz** wpisy `add` z flagą `identical` (pliki bez zmian).

---

## 6. Format pliku `.xdp`

Zwykły **ZIP bez kompresji danych** (xdelta już kompresuje; ZIP64 automatycznie > 4 GB; można go otworzyć 7-Zipem):

```
manifest.json
d/000001.xdelta    ← delta VCDIFF dla pliku zmodyfikowanego
a/000002.bin       ← pełna kopia pliku: nowego albo (identical:true) bez zmian względem oryginału
```

`manifest.json`:
```jsonc
{
  "format": "xdelta-folder-patch", "version": 3,            // 1 = bez nowych funkcji, 2 = rootFolder i/lub identical, 3 = outPath
  "name": "…", "description": "…", "createdAt": "ISO", "createdWith": "XDelta Folder Patcher x.y.z", "xdelta": "3.3.0",
  "rootFolder": "NazwaFolderu",                              // (v2, opcjonalne) nazwa wskazanego folderu ze zmodyfikowanymi plikami
  "options": { "level": 6, "secondary": "default", "checksum": true, "srcWindowMB": 64 },
  "files": [
    { "id": 1, "path": "data/maps/level1.bin",                 // ścieżka ORYGINAŁU – tylko do znalezienia źródła
      "outPath": "romfs/data/maps/level1.bin",                  // (v3) ścieżka w folderze ZMODYFIKOWANYM – tu trafia wynik
      "type": "delta", "entry": "d/000001.xdelta",
      "sourceSize": 0, "sourceSha256": "…", "targetSize": 0, "targetSha256": "…", "patchSize": 0 },
    { "id": 2, "path": "data/new.dat", "type": "add", "entry": "a/000002.bin",
      "targetSize": 0, "targetSha256": "…", "patchSize": 0 },
    { "id": 3, "path": "data/same.bin", "type": "add", "identical": true, "entry": "a/000003.bin",   // (v2) plik bez zmian
      "sourceSha256": "…", "targetSize": 0, "targetSha256": "…", "patchSize": 0 }
  ]
}
```
Zasady kompatybilności: nowszy `version` niż obsługiwany (`VERSION = 3` w `patchfile.cjs`) → czytelny błąd. `outPath` jest opcjonalne
(brak = zachowanie jak w v1/v2: wynik pod ścieżką znalezioną w folderze głównym); starsze wersje programu odrzucą patch v3 (sprawdzają `version`).
Przy `keepLayout:false` i bez nowych funkcji patch nadal jest zapisywany jako **v1**, z `rootFolder`/`identical` jako **v2**. Ścieżki z manifestu są walidowane
(`util.safeJoin`: brak `..`, dysków, ścieżek absolutnych); `rootFolder` musi być jednym bezpiecznym segmentem.
Zmiana formatu = podniesienie `VERSION` w `patchfile.cjs` + zmiana w `lite/XdpLite.cs` (`ReadManifest`) + opis tutaj.


### 6a. Samodzielny patcher `.exe` (od 1.4.0)
```
[ bajty XDelta-Patcher-Lite.exe ][ bajty patcha .xdp ][ int64 LE: długość .xdp ][ 8 bajtów ASCII: "XDPEXE01" ]
```
- Format patcha `.xdp` **się nie zmienia** (nadal v1/v2/v3) – `.exe` jest tylko opakowaniem. Stopka ma 16 bajtów; `stubLen = rozmiar − 16 − długość`.
- Zapis: `core/exe.cjs → makeExe` (Node) albo `Engine.MakeSelfExtractor` (Lite – kopiuje **samego siebie** bez ewentualnego wcześniejszego patcha); plik powstaje jako `*.tmp` i jest przemianowany.
- Odczyt: Lite przy starcie woła `Engine.ReadFooter(Application.ExecutablePath)`; jeśli jest znacznik – `Engine.ExtractPayload` do `%TEMP%\XDeltaPatcherLite-embedded\embedded-<pid>.xdp`
  (usuwany po zamknięciu) i okno pracuje w trybie „wbudowanym” (pole patcha zablokowane, tytuł z nazwą patcha, brak przycisku „Zapisz jako .exe…”).
- Wzorzec (stub) = `XdpLite.exe`; szukany kolejno: `XDP_LITE_STUB` → `resources/bin/XdpLite.exe` → `<projekt>/bin/XdpLite.exe` → `cwd/bin/` → `release/XDelta-Patcher-Lite-*.exe`.
  `build-lite.ps1` kopiuje zbudowaną Lite do `bin\XdpLite.exe`; `build.bat full|all` buduje Lite przed pakowaniem Electrona.
- **Zmiana układu stopki = zmiana w `exe.cjs` i w `XdpLite.cs` (Engine.ReadFooter / MakeSelfExtractor) oraz test `--selfcheck`.** Programy bez podpisu cyfrowego mogą być oznaczane przez SmartScreen/antywirusy.

---

### 6b. (WYCOFANE w 1.10.0) Klucz uruchomienia patcha `XDPEXE02` – dawny 3. rodzaj patcha (1.8.0–1.9.0)

> **Historia.** Od 1.10.0 kod (`exe.cjs`, `XdpLite.cs`, Rust) rozpoznaje stopkę `XDPEXE02` wyłącznie po to, by zgłosić czytelny błąd („Plik pochodzi ze starszej wersji programu…”). Aktualny 3. rodzaj patcha opisuje §6c.

Trzeci rodzaj pliku wynikowego z zakładki „Buduj” (karta **„Rodzaj patcha”**, obok „Delta – oryginał + zmodyfikowane pliki”
i „Bez oryginału – same zmodyfikowane pliki”). **Klucz to plik wykonawczy nie mający nic wspólnego z plikami zmodyfikowanymi:**
nie ma w nim żadnych danych patcha (0 bajtów do wyciągnięcia), tylko wskazanie pliku `.xdp`, który musi leżeć obok.

```
[ bajty XDelta-Patcher-Lite/Mini.exe ][ opis JSON ][ int64 LE: długość opisu ][ 8 bajtów ASCII: "XDPEXE02" ]
```

- **Opis (payload) to wyłącznie JSON** – kilkaset bajtów, bez żadnych plików z patcha:
  `{"kind":"xdp-key","keyVersion":1,"patch":"nazwa.xdp","patchSize":123,"patchSha256":"…","patchName":"nazwa","createdWith":"…","createdAt":"…"}`.
- **Stopka ma 16 bajtów** – identyczny układ jak w §6a, tylko inny znacznik: `XDPEXE01` = samodzielny patcher
  (patch w środku), `XDPEXE02` = **klucz** (patch osobno). Stąd `readFooter` zwraca teraz pole
  `kind: 'patch' | 'key'`; **zmiana znaczników = zmiana `electron/core/exe.cjs` ORAZ `lite/XdpLite.cs`
  (`FooterMagic` / `FooterMagicKey`, `ReadFooterCore`) oraz test `--selfcheck`.**
- **Tworzenie:** `electron/core/exe.cjs → makeKey({ patchFile, outFile, stub })` (Node) albo `Engine.MakeKey` (Lite);
  przy budowie – opcja `makeKey` w `BuildOptions` → wynik `keyFile` = `<nazwa>-klucz.exe` obok `<nazwa>.xdp`
  (w Lite: checkbox **„Utwórz klucz .exe (bez danych patcha)”**). Klucz powstaje z tego samego stuba co samodzielny
  patcher (`bin/XdpApply.exe` / `XdpLite.exe`), więc program w środku jest „na czysto” – bez wcześniejszego patcha.
- **Odczyt:** `exe.readKey(file)` → opis; `exe.resolveKey(file)` → ścieżka `.xdp` **leżącego obok klucza**
  (dokładnie po nazwie z opisu; zapas: jedyny `*.xdp` w folderze) + weryfikacja **rozmiaru i SHA-256** –
  niezgodny plik jest odrzucony czytelnym błędem, brak pliku → „Klucz nie odnalazł pliku patcha …”.
  `patchfile.openPatch` dla `.exe` ze znacznikiem `XDPEXE02` otwiera wskazany `.xdp` i zwraca go z polem
  `key: { exe, patch, name, fallback }` (a `embedded` zostaje `false`).
- **Stosowanie zachowuje się jak zwykły patch** (oryginał + zmodyfikowane pliki): `apply.inspect/verifyPatch/run`
  przyjmują ścieżkę klucza tak samo jak `.xdp`; `patchHashes` dla klucza zwraca `key.patchSha256` z opisu
  i **nie** liczy `payloadHashes` (nie ma czego hashować jako patcha). `extractPayload` na kluczu zgłasza
  „nie zawiera danych patcha”, a `makeExe` nie przyjmuje klucza jako źródła.
- **Lite / Mini:** `Program.Main` widzi stopkę `XDPEXE02` → tryb „wbudowany” (`keyMode`), `OpenPatchZip`
  wywołuje `ResolveKeyPatch` i otwiera `.xdp` obok – **nic nie trafia do `%TEMP%`**; w polu patcha widać
  „(klucz – plik .xdp leży obok programu)”. Przycisk „Wypakuj .xdp…” nie jest dostępny (nie ma czego wypakować).
- **Rozsyłanie odbiorcy:** dwa pliki – `nazwa.xdp` + `nazwa-klucz.exe` (oboje w tym samym folderze).
  Klucz jest tylko „kluczem do uruchomienia”, więc nie zastępuje patcha – bez `.xdp` nie działa.
- Testy: `node scripts/selftest.cjs` (sekcja „klucz uruchomienia patcha”) – układ bajtów, znacznik,
  brak danych w kluczu, `resolveKey` (znalezienie + odrzucenie niezgodnego pliku), stosowanie przez klucz,
  `build.run(makeKey)`, odrzucenie klucza jako źródła `makeExe`.

### 6c. Opis oryginału – 3. rodzaj patcha „Oryginał inny + zmodyfikowane pliki” (od 1.10.0, format v5)

Powstaje **tylko plik `.xdp`** (bez `.exe`): wszystkie zmodyfikowane pliki w całości (wpisy `add`, `standalone` w manifeście nie jest ustawiane, `requiresOriginal:true`) + w manifeście blok **`lock`**
opisujący DOWOLNY oryginał („klucz”: skróty, inna gra… – nie musi mieć nic wspólnego ze zmodyfikowanymi plikami). Manifest ma wtedy **`version: 5`** (zwykłe patche nadal v4 – starsze programy odrzucą v5 zamiast zignorować klucz).
```jsonc
"lock": { "kind":"xdp-original", "version":1, "method":"sha256"|"size", "rootType":"folder"|"file", "rootName":"…", "createdAt":"ISO", "createdWith":"…",
          "files":[ { "path":"data/maps/level1.bin", "size":123, "sha256":"…" } ] }   // sha256 tylko przy method:"sha256"
```
Zasady dopasowania (`lock.cjs → verify`, Lite: `Engine.VerifyOriginal`, Rust: `lock::verify` – **muszą być identyczne**):
- oryginał = **FOLDER**: dla każdego wpisu szukamy plików o tej samej nazwie (bez wielkości liter) z najdłuższym wspólnym „ogonem” ścieżki; wpis jest zgodny, gdy KTÓRYKOLWIEK kandydat o najlepszym ogonie ma ten sam rozmiar (i sumę przy `sha256`). Wszystkie wpisy muszą być zgodne.
- oryginał = **POJEDYNCZY PLIK**: zgodność z KTÓRYMKOLWIEK wpisem (ta sama nazwa albo – gdy nazwy nie ma na liście – ten sam rozmiar i suma).
- Bramka: `apply.run` **nie rusza żadnego pliku**, dopóki oryginał nie jest zgodny (błąd z listą pierwszych 5 niezgodności); bez wskazanego oryginału: „Ten patcher wymaga wskazania oryginału…”.
Zgodność wstecz: opis w pliku `.exe` ze stopką `XDPEXE03` (`[stub][.xdp][lista JSON][int64 dł. .xdp][int64 dł. payloadu][XDPEXE03]`, `makeExe({lock})`) jest nadal czytany i ma pierwszeństwo nad `manifest.lock`; UI go już nie tworzy.

## 7. Przepływy

### Buduj patch (`core/build.cjs`)
0. **Tryb pary plików** (oba wejścia to pliki): pomijane skanowanie i dopasowanie – jeden wiersz `rel = nazwa pliku zmodyfikowanego`, `storePath = nazwa oryginału`;
   `outPath` (v3) = `rel`, `rootFolder` nie jest zapisywany. Dalej jak niżej (hash, delta albo „bez zmian”).
1. Skan obu folderów (z filtrem ignorowanych wzorców).
2. `matchAll` → wiersze (`exact/suffix/ambiguous/new`). **Podgląd (`analyzeForUi`) dodatkowo wykrywa pliki bez zmian**
   (`markIdentical`: SHA-256 liczone tylko dla par o równym rozmiarze) → flaga `identical` + `identicalCount`.
   UI pokazuje podgląd; użytkownik może odznaczyć pliki.
3. Dla każdego pliku: `new` (albo oryginał o rozmiarze 0) → typ `add`; w przeciwnym razie SHA-256 oryginału i zmodyfikowanego –
   jeśli równe → **„bez zmian”**: z opcją `includeIdentical` trafia do patcha jako `add` + `identical:true`, bez niej jest pomijany
   (w obu przypadkach wchodzi do listy wyników ze statusem `identical` i flagą `included`); inaczej `xdelta encode` do katalogu
   roboczego `.xdp-work-*` obok pliku wyjściowego.
4. Jakikolwiek błąd pliku → **patch nie jest zapisywany** (brak cichych, niepełnych patchy).
4a. **(1.10.0) Rodzaj „Oryginał inny”** (`makeLocked`): `lock.scan(originalPath)` (rozmiary + SHA-256 albo same rozmiary) przed przetwarzaniem; wszystkie pliki jako `add`; manifest v5 z `lock`; `makeExe` ignorowane.
5. Opcja `keepLayout` (domyślnie **włączona**) → w każdym wpisie `outPath = <ścieżka względna w folderze zmodyfikowanym>` (manifest v3).
   Opcja `includeRootFolder` → `manifest.rootFolder = nazwa folderu zmodyfikowanego`. Zapis ZIP (`patchfile.writePatch`) do `*.tmp`
   i zmiana nazwy na docelową. Katalog roboczy jest usuwany.
6. Opcja `makeExe` → po zapisie `.xdp` powstaje `<nazwa>.exe` (`exe.makeExe`); błąd (np. brak `XdpLite.exe`) tylko ostrzega (`exeError`).
7. Wynik: `{ ok, outFile, patchSize, counts{delta,added,identical,identicalIncluded}, rootFolder, keepLayout, pair, exeFile?, exeError?, files[], durationMs }`.
   UI pokazuje listę plików „bez zmian” (z oznaczeniem w patchu / pominięty) i przycisk „Zbuduj ponownie z plikami bez zmian”.

### Zastosuj patch (`core/apply.cjs`, Lite: `Engine.Apply`)
0. **(1.9.0) Oryginał = folder albo plik.** `resolveRoot` (Lite: `Directory.Exists`/`File.Exists` w `Engine.Apply`) rozpoznaje rodzaj ścieżki. Dla **pliku**: folder główny = folder pliku
   (to on jest bazą trybu „w miejscu” i kopii `_xdp_backup`), a zamiast skanowania i `matchAll` działa `matchSingleFile` (Lite: `Engine.MatchSingleFile`) – wpis patcha (delta lub „bez zmian”) wybierany jest
   kolejno: **(a) po nazwie pliku** (bez wielkości liter; przy kilku wpisach o tej nazwie rozstrzyga SHA-256 źródła/wyniku), **(b) po sumie SHA-256** (plik mógł zostać przemianowany),
   **(c) jedyny wpis patcha** wymagający źródła (np. para plików `1.txt → 1.jpg` – nazwa pliku nie ma znaczenia). Pozostałe delty dostają status „brak źródła” (pomijane), wpisy `add`
   i „bez zmian” bez pliku są zapisywane z patcha jak zawsze. **Ochrona:** w trybie „nowy folder” wynik, który trafiłby dokładnie na wskazany plik (folder wyjściowy = folder pliku
   i ta sama nazwa), kończy się błędem pliku (oryginał nietknięty); kopiowanie „już załatanych” pomija ten sam plik (`copyUnlessSame` / `CopyUnlessSame`). Kontrola „folder wyjściowy = folder główny”
   dotyczy tylko oryginału-folderu. Działa tak samo dla `.xdp`, samodzielnego `.exe` i klucza `.exe` (wszystkie otwierają ten sam patch).
1a. **(1.10.0) Bramka oryginału:** patch z opisem oryginału (`manifest.lock` albo `XDPEXE03`) porównuje wskazany oryginał z opisem (`checkOriginal` → `lock.verify`); niezgodny = błąd i **zero zmian na dysku**.
1. Odczyt manifestu, skan folderu głównego (dla pliku – pkt 0), dopasowanie wpisów `delta` i `add+identical`; zwykłe wpisy `add` mapowane przesunięciem prefiksu.
2. Tryb „nowy folder” + `rootFolder` w patchu + `useRootFolder` ≠ false → baza zapisu to `<wyjście>/<rootFolder>`.
3. Dla `delta`: SHA-256 źródła → (= `targetSha256` ⇒ „już załatany”; ≠ `sourceSha256` ⇒ „zła wersja”, pominięty, chyba że
   włączono „Ignoruj niezgodność”) → `xdelta decode` (delta czytana strumieniem z ZIP) do pliku tymczasowego → weryfikacja SHA-256 wyniku.
   Dla `add+identical` z odpowiednikiem w folderze głównym: równy SHA ⇒ „już załatany” (w trybie folder – kopia do wyniku, więc wynik jest kompletny),
   różny ⇒ plik jest odtwarzany z patcha. Bez odpowiednika ⇒ zapis jak nowy plik.
4. Ścieżka zapisu (`finalRel`): tryb **folder** + `useLayout` ≠ false + wpis ma `outPath` → **`outPath`** (struktura folderu zmodyfikowanego,
   np. `romfs/…`, `exefs/…`); w pozostałych przypadkach `outRel` (ścieżka znaleziona w folderze głównym; dla nowych plików – przesunięcie prefiksu).
   Tryb **inplace** zawsze używa `outRel`, bo nadpisuje oryginały tam, gdzie leżą.
   Zapis: tryb **folder** – `<baza>/<finalRel>`; tryb **inplace** – oryginał do `<root>/_xdp_backup/<RRRRMMDD-GGMMSS>/<outRel>`
   (jeśli kopia włączona; ścieżka = `finalRel`), potem nowy plik na miejsce (przy błędzie następuje przywrócenie).
5. Raport: załatane / nowe / już załatane / brak źródła / zła wersja / błędy.

---

## 8. Wersja Lite (`lite/XdpLite.cs`)

- Jeden plik, **C# 5** (kompilator `csc.exe` z .NET Framework 4.x: bez `$""`, `?.`, `nameof`, `out var`, wyrażeń `=>` w członkach).
  Referencje: System.Windows.Forms, System.Drawing, System.Web.Extensions (`JavaScriptSerializer` do manifestu), System.IO.Compression(.FileSystem).
- `Engine` = port logiki stosowania: odczyt `.xdp` (`ZipFile`), manifest v1/v2/v3 (`outPath` → `PatchEntry.OutPath`, `PlanRow.FinalRel`), skan folderu, dopasowanie po strukturze z głosowaniem,
  SHA-256, `xdelta3.exe -d -c -f -a -B … -s <źródło>` ze strumieniami stdin/stdout, tryby folder/w miejscu, backup, `rootFolder`, `identical`,
  anulowanie. Zmienna `XDP_XDELTA3` nadpisuje ścieżkę xdelta (testy/diagnostyka). Folder wyjściowy leżący **wewnątrz** folderu głównego nie jest skanowany
  (`skipDir`), więc ponowne uruchomienie nie widzi wyników poprzedniego. `CreateHardLink` (kernel32) jest w `try/catch` – przy braku API następuje zwykła kopia.
- **Motyw jasny/ciemny (1.4.0):** `Theme` (paleta: `Bg, Panel, PanelOff, Fg, Muted, Border, Accent, Disabled, OffFill, PrimaryOff*, Error, Track`), przycisk „Motyw: ciemny/jasny” (prawy górny róg),
  zapis w `settings.ini` (`theme=dark|light`; bez wpisu – ustawienie Windows `AppsUseLightTheme`), pasek tytułu przez `DwmSetWindowAttribute` (atrybut 20, zapas 19), ciemne paski przewijania dziennika (`SetWindowTheme`).
  **Przyczyna „znikających napisów” w ciemnym motywie:** systemowe `CheckBox`/`RadioButton`/`Button`/`TextBox` w stanie `Enabled=false` rysują tekst kolorem `GrayText` niezależnie od `ForeColor`.
  Dlatego kontrolki są rysowane samodzielnie (`ThemedButton`, `ThemedCheck`, `ThemedRadio`, wspólne `TogglePaint`), a pola tekstowe „wyłączamy” przez `ReadOnly` + kolory motywu (`SetBox`). **Nowych kontrolek nie dodawać jako systemowych – używać klas `Themed*`.**
- **Samodzielny `.exe` (1.4.0):** przycisk „Zapisz jako .exe…” (`Engine.MakeSelfExtractor`), tryb „wbudowany” przy starcie (`Program.Main` → `Engine.ReadFooter/ExtractPayload`), pole patcha akceptuje też `.exe` z patchem. Patrz §6a.
- **Klucz `.exe` (1.8.0, 3. rodzaj patcha):** `Engine.ReadKeyFooter` / `ReadKey` / `IsKeyFile` / `ResolveKeyPatch` / `MakeKey` (+ `OwnStubLength` – długość programu bez wcześniejszego patcha lub klucza). `Program.Main` widzi stopkę `XDPEXE02` → tryb „wbudowany” z flagą `keyMode`, `OpenPatchZip` otwiera `.xdp` **leżący obok klucza** (po weryfikacji rozmiaru i SHA-256) – bez wypakowywania czegokolwiek do `%TEMP%`. W oknie: podtytuł „Klucz uruchomienia patcha…”, krok „1. Klucz (patch leży obok programu)”, pole patcha „(klucz – plik .xdp leży obok programu)”. W „Buduj patch” checkbox **„Utwórz klucz .exe…”** (`BuildOptions.MakeKey` → `BuildResult.KeyFile/KeyError/KeyHashes`, dopisywany do `<patch>.sha256`). Patrz §6b.
- `xdelta3 -d` dostaje `-a` tylko gdy `-V` zgłasza wersję ≥ 3.3 (`Engine.SupportsNoArmor`, wynik w pamięci podręcznej; brak odpowiedzi = zakładamy wbudowane 3.3.0).
- UI: plik patcha → folder główny → tryb zapisu + folder wyjściowy → checkboxy (folder główny z patcha, **struktura folderu z patcha**, kopia zapasowa,
  ignoruj niezgodność) → „Zastosuj patch”, „Anuluj”, **„Wyczyść wszystko”**, pasek postępu, log. Drag & drop: `.xdp` = patch, pierwszy folder = folder główny, drugi = wyjście.
  Folder wyjściowy jest podpowiadany automatycznie (`<folder główny>_patched`, `SuggestOut`). Wywołania z wątku roboczego do UI idą przez `UiPost`
  (bezpieczne po zamknięciu okna). Tytuł okna zawiera wersję. Argument wiersza poleceń: ścieżka `.xdp` (np. „Otwórz za pomocą” / upuszczenie pliku na EXE). Ostatnie ścieżki: `%APPDATA%\XDeltaPatcherLite\settings.ini`.
- **Dwa warianty z jednego pliku:** Lite (domyślnie) – stosuje i buduje (`BuildForm`, `Engine.Build*`, w `#if !APPLY_ONLY`); **Mini** (`/define:APPLY_ONLY`) – tylko stosuje.
  Podgląd dopasowania ma tylko pełna wersja.
- **Napisy w Mini (1.7.0):** same krótkie etykiety, bez opisów: brak podtytułu pod nazwą programu, „1. Plik patcha (.xdp)”, „3. Gdzie zapisać”, „Nowy folder” / „W miejscu”,
  „Odtwórz strukturę folderu z patcha”, „Kopia zapasowa”, „Ignoruj niezgodność wersji”, jednowierszowa informacja o patchu (nazwa · liczba plików · rozmiar wyniku),
  kroki 2: „Folder główny (oryginał)” / „Folder docelowy” / „Folder główny (opcjonalnie)”. W Lite zostają dłuższe opisy, ale **bez** podpowiedzi „(np. romfs, exefs)”
  (także w oknie „Buduj patch”) i z nagłówkiem „3. Gdzie zapisać”. Napisy specyficzne dla wariantu są w `#if APPLY_ONLY … #else … #endif` w `MainForm`.
- **Okno wyboru folderu (1.7.0): `FolderPicker.Pick(owner, tytuł, ścieżka)`** – COM `IFileOpenDialog` + `FOS_PICKFOLDERS|FOS_FORCEFILESYSTEM` (to samo okno co w Eksploratorze: pasek adresu,
  szybki dostęp, wyszukiwarka, „Nowy folder”). .NET Framework 4.x w `FolderBrowserDialog` pokazuje stare okno-drzewko „Przeglądanie w poszukiwaniu folderu”, więc jest tylko **zapasem**
  (gdy COM zawiedzie). Okno startuje w najbliższym istniejącym folderze z pola. **Nowych wyborów folderu nie robić przez `FolderBrowserDialog`.** Pliki: nadal `OpenFileDialog`/`SaveFileDialog`.
- **Ikona (1.7.0):** `lite/icon.ico` jest wstawiana do `.exe` (`/win32icon`) – ikona pliku w Eksploratorze i na pasku zadań; `AppIcon.Get()` (`Icon.ExtractAssociatedIcon` na własnym `.exe`) ustawia ją
  w oknie głównym i w „Buduj patch” (`Icon = AppIcon.Get()`), więc nie powiększa pliku drugim zasobem. Samodzielne patchery `.exe` (kopie Mini/Lite) dziedziczą ikonę.
- **Oryginał = folder lub plik (1.9.0):** krok 2 okna ma dwa przyciski – „Folder…” (`bRoot`, `FolderPicker`) i „Plik…” (`bRootFile`, `PickAnyFile` – `OpenFileDialog`, dowolny typ); etykieta kroku:
  „2. Oryginał (folder lub plik)” (Mini) / „2. Oryginał (folder główny albo pojedynczy plik)” (Lite). `SuggestOut` dla pliku podpowiada `<folder>\<nazwa bez rozszerzenia>_patched`.
  `Engine.Apply` ustawia pole `rootFileAbs` (ścieżka pliku), `Plan(m, rootDir, rootFile)` woła `MatchSingleFile`, `FinishFile` odrzuca nadpisanie oryginału. Napisy specyficzne dla wariantu nadal w `#if APPLY_ONLY`.
- **Każda zmiana w §6/§7 (format, zasady stosowania) wymaga odpowiedniej zmiany w `lite/XdpLite.cs`.**

---

## 9. Konwencje dla osób (i agentów) zmieniających kod

- Logika patchowania **tylko** w `electron/core/*.cjs` (bez importów z `electron`), żeby dało się ją testować `selftest.cjs`.
- Nowy kanał IPC: dodaj w `main.cjs` (`handle(...)`), w białej liście `preload.cjs`, w `bridge.ts`, w `mock.ts` i w tabeli §4.
- Nowe pola wyników/analiz: zaktualizuj `src/lib/types.ts` oraz `mock.ts`.
- Nowe opcje budowania: `normOptions` w `build.cjs`, `BuildOptions` w `types.ts`, `DEFAULT_BUILD_OPTIONS`, UI (`BuildTab`), mock.
- Nie edytuj ręcznie `package.json` (zależności tylko przez `npm install`, wersja przez `npm version`) ani `vite.config.ts`.
- Nowe pliki w `electron/` używają rozszerzenia `.cjs`.
- Po zmianach: `npx tsc --noEmit`, `node scripts/selftest.cjs`, `npm run build`; po zmianach w `lite/XdpLite.cs` także `bash scripts/litetest/run.sh`.
- Teksty UI są po polsku.
- Pliki `.bat` zapisuj z końcami linii CRLF i bez polskich znaków w komunikatach (kodowanie konsoli).
- Wywołania xdelta ze strumieniami wymagają `-a` dla wersji ≥ 3.3.0 (patrz §4) – nie usuwać.
- Format stopki `.exe` (§6a) jest wspólny dla `exe.cjs` i `XdpLite.cs` – zmieniaj oba i test `--selfcheck`.
- Lite/Mini: napisy specyficzne dla wariantu w `#if APPLY_ONLY`; w Mini tylko krótkie etykiety (bez opisów i „np. …”). Wybór folderu tylko przez `FolderPicker.Pick`; ikona okna przez `AppIcon.Get()`.
- **Po każdej zmianie `lite/XdpLite.cs`: `bash scripts/litetest/compile.sh`** (cały plik, Lite + Mini, C# 5). Metody **statyczne** silnika nie mogą wołać metod instancyjnych (`HashFileMulti`, `Check`, `Log` – używaj `Sha256OfFile`), a `Stream.Read` przyjmuje `int` (rzutuj `long`).
- **Rust (1.12.0):** logika patchowania tylko w bibliotece `rust/src/*.rs` (bez zależności od `egui`); interfejs w `rust/src/ui/`; po zmianach `cd rust && cargo test --no-default-features` oraz `cargo check --all-targets`. Zmiana formatu `.xdp`/stopki = zmiana w **czterech** miejscach: Node (`patchfile.cjs`/`exe.cjs`), C# (`XdpLite.cs`), Rust (`patchfile.rs`/`exe.rs`) i ten plik. Nowe opcje budowy: `BuildOptions` w `build.rs` + `build_tab.rs`.
- **Rust – zasoby (1.12.1):** **nigdy** `include_bytes!`/`include_str!` ze ścieżką względną poza `rust/` (np. `../../../build/…`) – brak takiego pliku (np. pominięty przy wgrywaniu na GitHub, binarne pliki PNG/ICO) przerywa kompilację błędem *„couldn't read …”*.
  Zasoby osadzane w programie dodaje `rust/build.rs` przez `OUT_DIR` (z zapasem na brak pliku), a ich kopie leżą w `rust/assets/`. `selftest.cjs` (sekcja „Rust: zasoby i build.rs”) pilnuje tej zasady oraz równości wersji `Cargo.toml` = `package.json`.
- Lite: kolory tylko z `Theme.*`, nigdy `Color.FromArgb` na sztywno w kontrolkach (poza gradientem paska postępu).

## 10. Znane ograniczenia / pomysły na rozwój
- **(Rust, 1.12.0)** Wbudowany koder VCDIFF nie robi kompresji wtórnej (djw/lzma/fgk) – delty są pakowane deflate w ZIP; opcja „Kompresja wtórna” jest zachowywana w manifeście, a „none” wyłącza deflate. Delty z kompresją wtórną (zbudowane Electronem/Lite) dekoduje zewnętrzny `xdelta3`, jeśli jest dostępny (`XDELTA3_PATH`, `bin\`, obok programu, PATH).
- **(Rust)** Wybór plików/folderów używa `rfd` (na Windows to natywne okna `IFileOpenDialog`); okna Rust nie były uruchamiane na Windows w środowisku, w którym powstały – przy pierwszym uruchomieniu sprawdź: wybór folderu, przeciąganie plików, ikonę, samodzielne `.exe`.
- Oryginał jako pojedynczy plik (1.9.0) dopasowuje tylko JEDEN wpis patcha; pozostałe delty są pomijane („brak źródła”). Aby zastosować cały patch wieloplikowy, wskaż folder.
- Brak obsługi usuwania plików (patch tylko dodaje/zmienia). Pomysły: wpis `type:"delete"` (format v4), skrypt/komenda po patchu, podpis patcha.
- Tryb pary plików: w trybie „w miejscu” wynik trafia pod nazwą **oryginału** (zasada §7.4) – zmiana nazwy działa w trybie „nowy folder”.
- Samodzielny `.exe` zawiera cały program Lite (~0,4–0,6 MB) + patch; nie jest podpisany.
- Brak wsparcia dla pojedynczych plików `.xdelta` z DeltaPatchera/xdelta CLI (można dodać tryb „klasyczny”).
- Tylko Windows x64 w paczce EXE (kod rdzenia działa też na Linux/macOS, jeśli dostępny jest `xdelta3` w PATH).
- xdelta 3.3.0 wymaga Windows 8+ (Windows 7 nie jest wspierany).
- Pliki bez zmian dołączone do patcha powiększają go o pełny rozmiar tych plików (nie są delta-kodowane – delta „identyczna” niczego by nie odtworzyła).
- Wersja Lite: brak podglądu dopasowania; ścieżki dłuższe niż 260 znaków mogą wymagać włączenia długich ścieżek w Windows.
- Patche zbudowane starszą wersją (< 1.2.0, format v1/v2) nie mają `outPath` – po zastosowaniu foldery typu `romfs/` nie są odtwarzane
  (UI pokazuje ostrzeżenie). Rozwiązanie: zbudować patch ponownie wersją ≥ 1.2.0.
- Aplikacje nie są podpisane cyfrowo (SmartScreen może ostrzegać).

## 11. Dziennik zmian
- **1.12.1** (naprawa: `cargo build` → `error: couldn't read src\ui\../../../build/icon-128.png` + przegląd całego projektu)
  - **Przyczyna:** `rust/src/ui/mod.rs` osadzał ikonę przez `include_bytes!("../../../build/icon-128.png")`, a plik `build/icon-128.png` (jak `build/icon.png` i `lite/icon.ico`) nie trafił do repozytorium `danerx77/xdrust` – binarne pliki zostały pominięte przy wgrywaniu.
  - **Naprawa:** (1) przywrócone brakujące pliki binarne (`build/icon.png`, `lite/icon.ico` ze starszego projektu `xd/14`; `build/icon-128.png` wygenerowany z `icon.png`); (2) **nowy katalog `rust/assets/`** (`icon-128.png`, `icon.ico`) – crate Rust nie zależy już od plików poza `rust/`;
    (3) `rust/build.rs` przepisany: kopiuje ikonę do `OUT_DIR/icon-128.png` (kolejność: `assets/` → `../build/icon-128.png` → `../build/icon.png`; brak = plik pusty + ostrzeżenie `cargo:warning`), a `ui::load_icon` używa `include_bytes!(concat!(env!("OUT_DIR"), "/icon-128.png"))` i przy pustym pliku zwraca `None` (okno bez ikony);
    (4) `rust/app.rc` jest teraz **szablonem** (`@ICON_LINE@`, `@VER_COMMA@`, `@VER_DOT@`) – `build.rs` generuje `OUT_DIR/app_gen.rc` z bezwzględną ścieżką ikony `.ico` (brak `.ico` = tylko VERSIONINFO) i wersją z `Cargo.toml`, więc wersję zmienia się już tylko w jednym miejscu (`npm version` + `Cargo.toml`).
  - `Cargo.toml`: `rust-version = "1.89"` (wymagają tego zależności, np. `zip 9`) – starszy Rust zgłosi to czytelnym komunikatem; `build-rust.bat` / `run-rust.bat` przy błędzie podpowiadają `rustup update stable`.
  - `selftest.cjs`: nowa sekcja „Rust: zasoby i build.rs” (ścieżki `include_*!`, `rust/assets/*`, PNG 128×128, zgodność wersji `Cargo.toml` ↔ `package.json`). Wersja pakietu **1.12.1** (`package.json`, `package-lock.json`, `Cargo.toml`, `Cargo.lock`).
  - **Zachowano wszystkie pliki** (Electron, React, C# `XdpLite.cs`, `.bat`, `.ps1`, testy, aplikacja Next.js w `1/`) – zmiany punktowe. Audyt: §19.
- **1.12.0** (przeniesienie wszystkich trzech wersji do Rust + przegląd i aktualizacja dokumentacji)
  - **Nowy katalog `rust/`** (§17): biblioteka `xdp` (cały rdzeń: format `.xdp` v1–v5, dopasowanie po strukturze, 3 rodzaje patcha, oryginał jako plik, weryfikacja oryginału, stopki `.exe`, sumy kontrolne) +
    **własny koder/dekoder VCDIFF (RFC 3284)** – wersje Rust **nie potrzebują `xdelta3.exe`** – + GUI w egui (`xdp-full`, `xdp-lite`, `xdp-mini`) + CLI `xdp`.
  - **Pełna / Lite / Mini = trzy pliki wykonywalne z jednego kodu** (`ui::Variant`): Pełna – 3 zakładki, podgląd dopasowania z filtrami/zaznaczaniem; Lite – stosowanie + budowa bez podglądu; Mini – tylko stosowanie, krótkie napisy.
  - **Zgodność:** patche `.xdp` z Electron/Lite (v1–v5) czyta i stosuje wersja Rust i odwrotnie; delty z kompresją wtórną (`-S djw/lzma/fgk`, domyślne w xdelta3 ≥ 3.0 z lzma) – przez opcjonalny zewnętrzny `xdelta3`; delty Rust dekoduje prawdziwy `xdelta3` (sprawdzone testem zgodności).
  - Nowe skrypty: `build-rust.bat`, `run-rust.bat`; `build.bat` – tryb `rust` ([5]); `selftest.cjs` lintuje także nowe `.bat`. Pakiet **1.12.0** (`npm version`).
  - **Zachowano wszystkie dotychczasowe pliki** (Electron, React, `XdpLite.cs`, `.bat`, `.ps1`, testy) – zmiany addytywne. Dokumentacja zsynchronizowana z kodem 1.10–1.11 (wcześniej opisywała 1.9.0) – audyt w §18.
  - Aplikacja webowa w piaskownicy (Next.js): strona z opisem, listą plików, AGENTS.md i pobraniem ZIP (`/api/download`), §14.
- **1.11.0** (odtworzone z kodu; wcześniej bez wpisu)
  - **Kompresja patcha:** poziom 0–9 + kompresja wtórna (`-S default|none|lzma|djw|fgk`) także w oknie „Buduj patch” wersji Lite (`rbLv0…rbLv9`, `rbSec*`, `Engine.SecondaryArg`), jak w pełnej wersji; gdy dany `xdelta3` nie zna wybranej kompresji – ostrzeżenie i powtórzenie z domyślną.
  - **Pełne kopie plików (`a/…`) są pakowane deflate** (poziom 0 = bez kompresji), delty (`d/…`) bez – xdelta już je kompresuje. Test `selftest.cjs`: patch ze skompresowanym nowym plikiem ≪ poziom 0.
  - Usunięto z opisów 3. rodzaju dopisek „(bez .exe)” i przykład „1.txt → 1.jpg” z tekstów interfejsu (pilnuje `selftest.cjs`).
- **1.10.0** (odtworzone z kodu; wcześniej bez wpisu)
  - **3. rodzaj patcha zmieniony: „Oryginał inny + zmodyfikowane pliki”** (§6c): `electron/core/lock.cjs`, `manifest.lock` (format **v5**), tylko `.xdp`; opcje `makeLocked` / `lockMethod` (`sha256` | `size`).
    **Usunięty dawny klucz `.exe` (`XDPEXE02`, `makeKey`, `patch:makeKey`)**; `XDPEXE03` (patch + opis oryginału w `.exe`) tylko do odczytu.
  - **Stosowanie:** bramka oryginału (`apply.checkOriginal`), IPC **`apply:verifyOriginal`** – zgodność oryginału pod polem „Oryginał” w pełnej wersji (`ApplyTab`) i w Lite/Mini (`lblOrigStatus`), także dla patchy z deltami (sumy SHA-256 źródeł: zgodny / już załatany / zła wersja).
  - Lite: `Engine.VerifyOriginal`, `ReadLock`, `LockToDict`, `MakeLocked` w `BuildOptions`.
- **1.9.0** (naprawa budowy Lite/Mini + oryginał jako folder LUB plik we wszystkich rodzajach patcha)
  - **Naprawa „nie da się zbudować Lite i Mini”** (`build.bat` → 4): `csc.exe` zgłaszał `CS1502/CS1503` (`Stream.Read(byte[], int, int)` z argumentem `long` w `Engine.ReadKey`)
    i `CS0120` (statyczne `Engine.MakeKey` wołało instancyjne `HashFileMulti`). Poprawki w `lite/XdpLite.cs`: rzutowanie `(int)(payloadLen - got)` oraz nowa statyczna `Engine.Sha256OfFile`.
    Przyczyna wpadki: 1.8.0 nie była kompilowana (brak Windows/.NET SDK w środowisku) – teraz każda zmiana przechodzi **`scripts/litetest/compile.sh`** (cały plik w C# 5, Lite + Mini; odtwarza oba błędy na starym kodzie).
  - **Oryginał = folder albo pojedynczy plik** przy stosowaniu **każdego rodzaju patcha** (zwykły `.xdp`, samodzielny `.exe`, klucz `.exe`): `apply.resolveRoot` + `matchSingleFile` (rdzeń),
    `Engine.MatchSingleFile` + `rootFileAbs` (Lite/Mini), przyciski „Folder…” / „Plik…” w pełnej wersji (`PathPicker kind="any"`) i w Lite/Mini, `rootIsFile` w wynikach (`types.ts`, `mock.ts`).
    Zasady dopasowania i zabezpieczenia – §7 pkt 0. Tryb „Bez oryginału” w zakładce „Buduj” przyjmuje także pojedynczy plik.
  - **Testy:** `selftest.cjs` (sekcja o pojedynczym pliku, ~14 asercji + kontrole Lite), `litetest/run.sh` (5 scenariuszy pliku w Lite i Mini), nowy `litetest/compile.sh`.
  - **Zachowano wszystkie pliki projektu** (`build.bat`, `build-lite.bat`, `run.bat`, `scripts/*.ps1`, Electron, React, Lite) – zmiany punktowe i addytywne, bez przebudowy od zera. Format `.xdp` (v1–v4) i stopki `XDPEXE01/02` **bez zmian**.
  - Wersja pakietu **1.9.0** (`npm version 1.9.0 --no-git-tag-version`).
- **1.8.0** (trzeci rodzaj patcha – plik wykonawczy „klucz”)
  - **3. rodzaj patcha: KLUCZ `.exe`** (§6b) – plik wykonawczy **bez żadnych danych patcha** (0 bajtów do wyciągnięcia),
    tylko opis JSON z nazwą/rozmiarem/SHA-256 wskazanego `.xdp` leżącego obok: stopka **`XDPEXE02`**
    (obok istniejącej `XDPEXE01` = samodzielny patcher z patchem w środku).
  - **Budowa (pełna wersja):** karta **„Rodzaj patcha”** w zakładce „Buduj” z trzema rodzajami:
    1. delta (oryginał + zmodyfikowane pliki), 2. bez oryginału (same zmodyfikowane pliki), 3. klucz `.exe`;
    opcja `makeKey` w `BuildOptions`, wynik `keyFile`/`keyError`/`keyHashes`, IPC **`patch:makeKey`**
    (`main.cjs`, `preload.cjs`, `bridge.ts`, `mock.ts`), sumy klucza dopisywane do `<patch>.sha256`.
  - **Stosowanie:** `exe.readKey` / `exe.resolveKey` (znalezienie `.xdp` obok klucza + weryfikacja rozmiaru i SHA-256),
    `patchfile.openPatch` zwraca `key:{exe,patch,name,fallback}`, `apply.inspect/verifyPatch` pokazują
    „klucz .exe – bez danych patcha”, `patchHashes` zwraca `key.patchSha256` zamiast `payloadHashes`;
    `extractPayload` i `makeExe` odrzucają klucz jako źródło.
  - **Lite / Mini:** `Engine.ReadKeyFooter/ReadKey/ResolveKeyPatch/MakeKey`, `IsKeyFile`, `OwnStubLength`,
    `OpenPatchZip` otwiera `.xdp` obok klucza (bez `%TEMP%`), tryb `keyMode` w oknie (napisy „Klucz …”,
    „(klucz – plik .xdp leży obok programu)”), checkbox **„Utwórz klucz .exe”** w „Buduj patch”.
  - **Testy:** `selftest.cjs` – sekcja „klucz uruchomienia patcha” (układ bajtów, znacznik, brak danych w kluczu,
    `resolveKey` + odrzucenie niezgodnego `.xdp`, stosowanie przez klucz, `build.run(makeKey)`, błędy `makeExe`/`extractPayload`).
  - **Dokumentacja:** §1, §4 (IPC), §6b (nowa), §11, §15. Wersja pakietu **1.8.0** (`npm version`).
    Zachowano **wszystkie** pliki projektu – zmiany są punktowe i addytywne, bez przebudowy od zera.
- **1.7.0** (Lite / Mini – ikony, napisy, normalne okna wyboru)
  - **Ikony w Lite i Mini:** dodano `lite/icon.ico` (16–256 px, z `build/icon.png`, przezroczyste rogi); `.exe` ma teraz ikonę (`/win32icon`), a okna – ikonę na pasku tytułu (`AppIcon`).
    `build-lite.ps1` ma `Ensure-Icon` (odtwarza plik, gdyby go zabrakło).
  - **Mini – same krótkie napisy** (patrz §8): bez podtytułu i opisów, „1. Plik patcha (.xdp)”, „3. Gdzie zapisać”, bez „(np. romfs, exefs)”.
  - **Lite:** „3. Gdzie zapisać”, usunięte „(np. romfs, exefs)” w opcji struktury (okno główne i „Buduj patch”).
  - **Normalne okno wyboru folderu** (`FolderPicker`, COM `IFileOpenDialog`) zamiast starego drzewka `FolderBrowserDialog` – we wszystkich przyciskach „Wybierz…”/„Folder…” (Lite, Mini, „Buduj patch”).
  - `selftest.cjs`: nowa sekcja „Lite / Mini: ikona, napisy, wybór folderu”. Wersja pakietu 1.7.0. Zachowano wszystkie pliki (`build.bat`, `build-lite.bat`, `run.bat`, skrypty, Electron, React) – bez przebudowy od zera.
  - Dokumentacja: ten plik uzupełniony o wersje 1.5.0–1.7.0 (wcześniej opisywał stan 1.4.0), trzy warianty programu, `build.bat`/`build-lite.bat` z Mini, audyt §15.
- **1.6.0** (odtworzone z kodu)
  - **Patch „tylko zmodyfikowane pliki” (bez oryginału):** każdy plik trafia do patcha w całości (`add`); manifest ma `standalone` / `requiresOriginal`; przy stosowaniu folder główny jest wtedy opcjonalny
    (pełna: `ApplyTab`, Lite: `Engine.NeedsOriginal/NeedsText`, etykieta kroku 2). Kod: `build.cjs` (tryb bez oryginału), `apply.cjs` (`describeNeeds`).
  - **Lite buduje patche:** okno „Buduj patch…” (`BuildForm`): foldery i pary plików, oba rodzaje patcha, folder główny, struktura, sumy dodatkowe, `.exe` – silnik `Engine.Build*` zgodny z rdzeniem Node (testy `litetest`).
  - **Wariant Lite Mini** (`APPLY_ONLY`, `XdpApply.exe` jako wzorzec patcherów), `build.bat`/`build-lite.bat` z wyborem wariantu.
- **1.5.0** (odtworzone z kodu)
  - **Sumy kontrolne:** `core/checksum.cjs` (CRC-32, MD5, SHA-1, SHA-256, SHA-512), zakładka „Sumy kontrolne”, format patcha **v4** (`sourceHashes`/`targetHashes`), „Sprawdź patch” (`patch:verify`, Lite: `Engine.VerifyPatch`),
    weryfikacja po zapisie.
  - Patch wbudowany w `.exe` czytany **bezpośrednio z pliku** (okno `[stubLen, stubLen+payloadLen)`) – bez wypakowywania do `%TEMP%`.
- **1.4.0**
  - **Lite: motyw jasny i ciemny** (przełącznik w oknie, zapamiętywany; domyślnie wg Windows) + **naprawa nieczytelnych napisów w ciemnym motywie** (wyłączone pola wyboru, przyciski, pola tekstowe) – własne rysowanie kontrolek.
  - **Samodzielny patcher `.exe`** (§6a): rdzeń `electron/core/exe.cjs`, `Engine.MakeSelfExtractor/ReadFooter/ExtractPayload` w Lite, IPC `patch:makeExe`, `exe:stub`, `dialog:saveExe`;
    opcja „Utwórz też samodzielny plik .exe” (Buduj), przycisk „Zapisz jako .exe…” (Zastosuj i Lite); pełna wersja otwiera też `.exe` z patchem (`resolvePatch`).
  - **Tryb „Para plików”** (Buduj): dwa pojedyncze pliki dowolnych typów/nazw (`1.txt` → `1.jpg`), IPC `dialog:file`, `PathPicker kind="file"`, flaga `renamed`, `pair` w wynikach.
  - `build.bat full|all` buduje Lite do `bin\XdpLite.exe` (wzorzec patcherów); `build-lite.ps1` kopiuje wynik do `bin\`; `electron-builder.yml` dołącza `XdpLite.exe` (opcjonalnie).
  - Lite: `-a` dla xdelta tylko ≥ 3.3.0 (`SupportsNoArmor`) – działa też z `XDP_XDELTA3` wskazującym starsze wersje (testy).
  - Testy: `selftest.cjs` (+ para plików, `.exe`), `litetest` (+ `--selfcheck`, zgodność stopki Node ↔ Lite); cały `XdpLite.cs` kompiluje się pod .NET 8 `LangVersion=5` bez ostrzeżeń.
  - Aplikacja webowa (Next.js) w piaskownicy: strona z opisem, FAQ, listą plików i pobraniem projektu (`/api/download`) – patrz §12.
- **1.3.0**
  - **Naprawa budowy Lite (`CS1566`):** `/resource` bez cudzysłowu wokół „plik,nazwa” (ścieżka względna) – patrz §3. Budowa Lite przeniesiona do `scripts\build-lite.ps1`.
  - **Naprawa `find: '/i': No such file or directory`** w `build.bat` (pełna ścieżka do `System32\find.exe`).
  - **Nowy `build-lite.bat`** – wersja minimalistyczna (tylko stosowanie patchy) budowana **bez Node.js/npm**; `build.bat lite` robi to samo.
  - Lite: poprawiony układ okna (pusty wiersz nad dziennikiem), `UiPost` (brak wyjątków po zamknięciu okna w trakcie pracy), automatyczna podpowiedź folderu
    wyjściowego, pominięcie folderu wyjściowego w skanie folderu głównego, `CreateHardLink` w `try/catch`, wersja w tytule okna.
  - Testy: `selftest.cjs` sprawdza skrypty `.bat/.ps1` (ASCII, CRLF, brak gołego `find`, poprawny `/resource`); nowy `scripts/litetest/` (silnik Lite pod .NET 8, C# 5).
- **1.2.0**
  - **Naprawa struktury (romfs/exefs):** nowy format patcha **v3** z `outPath` – wynik stosowania odtwarza strukturę folderu zmodyfikowanego
    (`romfs/…` + `exefs/…`), zamiast gubić prefiks odpowiadający „korzeniowi” oryginału (wcześniej powstawało `bin/…` + `exefs/…`).
    Opcje: „Zachowaj strukturę folderu zmodyfikowanego” (build, domyślnie wł.), „Odtwórz strukturę folderu z patcha” (apply); `useLayout` w `apply:run`,
    `keepLayout` w opcjach budowy; podgląd pokazuje „wynik: …” / „zapis: …”; Lite obsługuje v3 (`Engine.LayoutOf`, `FinalRel`).
  - **Folder wyjściowy / nazwa pliku (Buduj):** folder + osobne pole nazwy pliku + „Zapisz jako…” (standardowe okno zapisu). Opis patcha w osobnej karcie.
  - **„Wyczyść wszystko”** w obu zakładkach pełnej wersji i w Lite (`useJob.reset`).
  - **`build.bat`:** przepisany bez bloków `if ( … )` z nawiasami w tekście (przyczyna zamykania się okna przy budowie Lite); log kompilatora
    `lite\obj\csc.log` wypisywany przy błędzie; zawsze `pause`; ponowne uruchomienie w `cmd /k` po dwukliku; kontrola `bin\xdelta3.exe`, `dist\index.html`.
  - Lite: metoda `Finalize` przemianowana na `FinishFile` (unikanie kolizji z destruktorem C#).
  - `selftest.cjs`: scenariusz `romfs` + `exefs`, `useLayout:false`, `keepLayout:false`, tryb „w miejscu”; wersja pakietu 1.2.0.
- **1.1.0**
  - **xdelta 3.3.0** (`get-xdelta.cjs` pobiera `xdelta3-3.3.0-windows-x86_64.zip`; znacznik wersji `bin/xdelta3.version`);
    naprawa „armor requires a seekable target” (flaga `-a` dla ≥ 3.3.0).
  - **Pliki bez zmian:** wykrywanie w podglądzie (licznik, filtr, badge), lista po budowie, checkbox „Dołącz pliki bez zmian”,
    przycisk „Zbuduj ponownie z plikami bez zmian”; nowy typ wpisu `add + identical` (format v2).
  - **Folder główny w patchu:** checkbox „Dołącz wskazany folder główny” (`rootFolder`) + „Odtwórz folder główny z patcha” przy stosowaniu.
  - **Folder wyjściowy patcha** w zakładce „Buduj” (bez okna zapisu po kliknięciu „Buduj”).
  - **Wersja minimalistyczna (Lite)** – `lite/XdpLite.cs`, EXE < 1 MB, tylko stosowanie patchy.
  - `build.bat` z wyborem: pełna / minimalistyczna / obie.
  - Domyślnie ignorowany `_xdp_backup/`; nowy komponent `Checkbox`; rozszerzony `selftest.cjs`.
- **1.0.0** – pierwsza wersja: zakładki „Zastosuj patch” i „Buduj patch”, format `.xdp` v1, dopasowanie po strukturze,
  tryby zapisu (nowy folder / w miejscu z kopią), weryfikacja SHA-256, `build.bat`, `run.bat`, selftest.

## 12. Przegląd budowy (audyt przy wersji 1.2.0) i uzasadnienie zmian

Stan zastany (po przeglądzie całego projektu): rdzeń `electron/core/*` (czysty Node, testowalny), cienka warstwa Electrona (`main.cjs`, `preload.cjs`),
UI React (`src/`), wersja Lite w C# (`lite/XdpLite.cs`) i skrypty `.bat`. Zachowano całą dotychczasową architekturę i API – zmiany są **addytywne**.

| Problem zgłoszony | Przyczyna | Rozwiązanie |
|---|---|---|
| `build.bat lite` kończy się błędem i zamyka okno | w `:build_lite` komunikat `(.NET Framework 4.x … 10/11)` w bloku `if not exist (…)` – nawias zamykał blok, cmd przerywał skrypt bez `pause` | przepisanie na `goto`, log `csc`, zawsze `pause`, tryb `cmd /k` po dwukliku (§3) |
| „Program zjada folder `romfs`” (wynik: `bin/` + `exefs/`) | w patchu zapisywano tylko ścieżkę **oryginału** (`storePath`); prefiks `romfs/` (≈ korzeń oryginału) znikał | format v3: `outPath` = ścieżka z folderu zmodyfikowanego; stosowanie w trybie folder używa jej (§6, §7) |
| nie da się zmienić nazwy pliku patcha / niewygodny wybór folderu wyjściowego | nazwa była ukryta w „Informacjach o patchu”, a jedyny wybór to okno „wybierz folder” | karta „Folder wyjściowy i nazwa pliku”: folder + pole nazwy + „Zapisz jako…” |
| brak szybkiego czyszczenia | – | „Wyczyść wszystko” (Buduj, Zastosuj, Lite) |

Mapa odpowiedzialności po zmianach: `build.cjs` (zapis `outPath`) → `patchfile.cjs` (VERSION 3) → `apply.cjs` (`layoutOf`, `finalRel`) → `types.ts`/`bridge.ts`/`mock.ts`
→ `BuildTab.tsx`/`ApplyTab.tsx` → `lite/XdpLite.cs` (`LayoutOf`, `FinalRel`, `cbLayout`, `ClearAll`) → `scripts/selftest.cjs`.

## 13. Przegląd budowy (audyt przy wersji 1.3.0) – „Lite nie chce się zbudować”

Zakres przeglądu: cały projekt (`electron/core/*`, `main.cjs`/`preload.cjs`, `src/`, `lite/XdpLite.cs`, `build.bat`, `run.bat`, `scripts/*`). Nic nie budowano od nowa –
poprawki są punktowe, architektura i format `.xdp` (v1/v2/v3) bez zmian.

Wynik uruchomienia zgłoszony przez użytkownika (`build.bat` → 2) i diagnoza:

| Objaw | Przyczyna | Rozwiązanie (1.3.0) |
|---|---|---|
| `find: '/i': No such file or directory` na początku `build.bat` | `echo %cmdcmdline% \| find /i …` – w `PATH` jest Git/MSYS, więc `find` to narzędzie uniksowe; przez to wykrywanie dwukliku nie działało (okno nie było „podtrzymywane”) | `"%SystemRoot%\System32\find.exe"` |
| `error CS1566: Błąd podczas odczytu pliku zasobów „…\bin\xdelta3.exe,xdelta3.exe”` | `/resource:"bin\xdelta3.exe,xdelta3.exe"` – cudzysłów wokół całości; `csc` traktuje to jako jedną ścieżkę (nie dzieli po przecinku) | `/resource:bin\xdelta3.exe,xdelta3.exe` (ścieżka względna bez spacji); budowa w `scripts\build-lite.ps1` |
| Lite wymagało Node.js/npm tylko po to, by pobrać `xdelta3.exe` i odczytać wersję | `build.bat lite` wołał `npm install` i `get-xdelta.cjs` | `build-lite.bat` / `build.bat lite`: PowerShell pobiera xdelta3 i czyta `package.json` – **Node.js niepotrzebny** |

Znaleziska w `lite/XdpLite.cs` (kod kompilował się poprawnie – sprawdzone `LangVersion=5` – ale były usterki wykonania):
- **układ okna:** wiersz z dziennikiem miał indeks o 1 za duży (`RowCount = RowStyles.Count + 1`) → pusty wiersz z `Percent 100` nad dziennikiem; poprawione;
- **wątki:** `BeginInvoke` po zamknięciu okna rzucał wyjątek z wątku roboczego → `UiPost`;
- **folder wyjściowy w głównym:** drugie uruchomienie widziało wynik pierwszego jako kandydatów (status `ambiguous`) → `skipDir`;
- **`CreateHardLink`:** brak obsługi wyjątku przy niedostępnym API → `try/catch` + kopia;
- **UX:** brak podpowiedzi folderu wyjściowego, gdy najpierw wybrano folder główny → `SuggestOut`; wersja w tytule okna.

Zweryfikowane (środowisko Linux: xdelta3 3.3.0 zbudowany ze źródeł, .NET SDK 8, PowerShell 7):
- `node scripts/selftest.cjs` – wszystkie testy rdzenia + lint skryptów `.bat/.ps1`;
- `bash scripts/litetest/run.sh` – silnik Lite (C# 5) daje pliki identyczne bajt-w-bajt jak folder zmodyfikowany (nowy folder, w miejscu + backup, nazwy spoza ASCII);
- cały `XdpLite.cs` (z WinForms) kompiluje się bez błędów i ostrzeżeń (`net8.0-windows`, `LangVersion=5`);
- `scripts/build-lite.ps1` – parsowanie, pobranie i rozpakowanie `xdelta3.exe` z GitHuba, poprawne argumenty dla `csc.exe` (atrapa kompilatora);
- `npx tsc --noEmit` i `npm run build` (pełna wersja – interfejs).
**Nie zweryfikowano** (brak Windows w środowisku): faktyczne uruchomienie `csc.exe` .NET Framework i działanie okna WinForms – po zmianach należy zbudować `build-lite.bat` na Windows.

Mapa odpowiedzialności za budowę Lite: `build-lite.bat` / `build.bat` → `scripts/build-lite.ps1` → `csc.exe` (`lite/XdpLite.cs` + `lite/obj/AssemblyInfo.g.cs`, zasób `bin/xdelta3.exe`) → `release/XDelta-Patcher-Lite-<wersja>.exe`.

Pomysły na dalszy rozwój (nie zrobione): tryb CLI w Lite (`/root:`, `/out:`, `/run`), podpisanie EXE, obsługa pojedynczych plików `.xdelta` (klasyczny tryb DeltaPatchera).

## 14. Uwaga o środowisku z podglądem webowym
(1.9.0: w piaskownicy Vite/React program jest w korzeniu, a `dist/index.html` to podgląd interfejsu z atrapą backendu `mock.ts`; reszta tej sekcji opisuje starszą piaskownicę Next.js.)
W piaskownicy (Next.js + PostgreSQL) cały program leży w podfolderze `xdelta-patcher/` (w tej wersji – 1.8.0 – korzeń piaskownicy = korzeń projektu, czyli folder `8/` z repozytorium `danerx77/xd`).
Korzeń piaskownicy to osobna, cienka aplikacja webowa: `src/app/page.tsx` (opis, nowości, FAQ, lista plików, `AGENTS.md`), `src/app/api/download/route.ts` (ZIP projektu bez `node_modules`,
`dist`, `release`, `lite/obj` i pobieranych `.exe`) oraz `src/lib/project.ts`. Folder `xdelta-patcher/` jest wyłączony z `tsconfig.json` i `eslint.config.mjs` aplikacji webowej.
Kod desktopowy sprawdzamy własnymi narzędziami: `cd xdelta-patcher && npx tsc --noEmit && node scripts/selftest.cjs && npm run build`.

**(1.12.0) Piaskownica Next.js:** program (z nowym katalogiem `rust/`) leży w `xdelta-patcher/`; korzeń to cienka aplikacja webowa: `src/app/page.tsx` (trzy wersje w Rust, trzy rodzaje patcha, budowanie, lista plików, `AGENTS.md`),
`src/app/api/download/route.ts` (ZIP przez `fflate`, bez `node_modules`, `dist`, `release`, **`rust/target`**, `lite/obj`, `bin/*.exe`), `src/lib/project.ts`. `xdelta-patcher/` jest wyłączony z `tsconfig.json` i `eslint.config.mjs`.
W piaskownicy Rust jest instalowany przez `rustup` i testowany `cargo test --no-default-features` (GUI sprawdzane `cargo check --all-targets` + kompilacja `xdp-full`; okna nie da się tam uruchomić – brak ekranu).

**(1.12.1) Piaskownica Vite/React (korzeń piaskownicy):** repozytorium `danerx77/xdrust` ma układ `1/` = aplikacja Next.js (opis + pobranie ZIP) + `1/xdelta-patcher/` = cały program. W piaskownicy z `npm run build` (Vite, `dist/index.html`)
korzeń zawiera **kopię interfejsu** `1/xdelta-patcher/src/` → `src/` (podgląd z atrapą `mock.ts`; alias `@` w `vite.config.ts` wskazuje na korzeniowe `src/`, więc nie da się importować wprost z podfolderu). Po zmianie interfejsu skopiuj `1/xdelta-patcher/src/` do `src/` (`rm -rf src && cp -r 1/xdelta-patcher/src src`).
W korzeniu piaskownicy do `package.json` dodano tylko `lucide-react` (przez `npm install`).

## 15. Przegląd obecnej budowy (audyt przy wersji 1.8.0)

Zakres: cały folder **`8/`** repozytorium (`electron/core/*`, `main.cjs`/`preload.cjs`, `src/`, `lite/XdpLite.cs`, `build.bat`, `build-lite.bat`, `run.bat`, `scripts/*`, `electron-builder.yml`, `AGENTS.md`).
Zasada: **nic nie budowano od nowa** – wszystkie pliki projektu (w tym `.bat`, `.ps1`, `XdpLite.cs`, rdzeń Electron i interfejs React) zostały zachowane; zmiany są punktowe i addytywne.

Przegląd przy wersji **1.8.0** (poprzedni audyt: §12 = 1.2.0, §13 = 1.3.0, powyższa tabela = 1.7.0):

| Obszar | Stan zastany | Decyzja / zmiana w 1.8.0 |
|---|---|---|
| Dokumentacja | audyt §15 opisywał 1.7.0; kod i `package.json` były w 1.7.0 | uzupełniona o **1.8.0**: §1 (trzy rodzaje patcha), §4 (IPC `patch:makeKey`), **nowa §6b** (format klucza), §8 (Lite), §11 (dziennik), §15 (ten audyt); folder `7/` → `8/`; wersja pakietu 1.8.0 (`npm version`) |
| `build.bat` / `build-lite.bat` / `run.bat` | kompletne: `full\|lite\|mini\|all`, CRLF, ASCII, bez `find`, `goto` zamiast bloków `if (…)`; przechodzą lint w `selftest.cjs` | **bez zmian** (nie trzeba ich ruszać – klucz powstaje w rdzeniu, nie w skryptach) |
| `scripts/build-lite.ps1` | poprawny (wersja z `package.json`, `Ensure-Icon`, `/resource` bez cudzysłowu) | bez zmian – pobiera teraz wersję 1.8.0 automatycznie |
| `electron/core/exe.cjs` | tylko `XDPEXE01` (samodzielny patcher) i `extractPayload` | **nowy 3. rodzaj patcha**: `MAGIC_KEY = XDPEXE02`, `readFooter` z polem `kind`, `readKey`, `makeKey`, `resolveKey` (znalezienie `.xdp` obok + weryfikacja rozmiaru/SHA-256), `makeExe` odrzuca klucz jako źródło |
| `electron/core/patchfile.cjs` / `apply.cjs` | `.xdp` albo `.exe` z patchem w środku | `openPatch` rozpoznaje klucz i otwiera wskazany `.xdp` (`key:{exe,patch,name,fallback}`, `embedded:false`); `inspect`/`verifyPatch` zwracają `key`, `patchHashes` – `key.patchSha256` zamiast `payloadHashes` |
| `electron/core/build.cjs` | `makeExe` (patch w środku `.exe`) | opcja **`makeKey`** → `<nazwa>-klucz.exe` obok `.xdp` + `keyFile`/`keyError`/`keyHashes` w wyniku i w `<patch>.sha256` |
| IPC (`main.cjs`, `preload.cjs`, `bridge.ts`, `mock.ts`) | biała lista kanałów bez klucza | dodany kanał **`patch:makeKey`** + `bridge.makeKey` + atrapa w `mock.ts` |
| Pełna wersja (React) | 3 zakładki, karta „Zawartość patcha” z checkboxami | karta **„Rodzaj patcha”** (3 rodzaje: delta / bez oryginału / klucz `.exe`), blokada checkboxa „samodzielny .exe” przy kluczu, wynik `keyFile` + sumy, w „Zastosuj” badge i opis „klucz .exe – bez danych patcha” |
| `lite/XdpLite.cs` (silnik) | `ReadFooter`/`MakeSelfExtractor`/`OpenPatchZip` tylko dla `XDPEXE01` | `ReadFooterCore(magic)`, `ReadKeyFooter`, `IsKeyFile`, `ReadKey`, `ResolveKeyPatch`, `MakeKey`, `OwnStubLength`; `OpenPatchZip` otwiera `.xdp` obok klucza; `MakeSelfExtractor` odrzuca klucz jako źródło |
| `lite/XdpLite.cs` (UI) | tryb „wbudowany” tylko dla patcha w środku | `keyMode` w `MainForm` (podtytuł, „1. Klucz (patch leży obok programu)”, pole „(klucz – plik .xdp leży obok programu)”), checkbox **„Utwórz klucz .exe…”** w „Buduj patch” (`MakeKey` → `KeyFile`/`KeyError`/`KeyHashes` w raporcie i w `.sha256`) |
| Silnik (`Engine`) i format `.xdp` | zgodny z rdzeniem Node (v1–v4, stopka `.exe`, sumy, brak oryginału) | format `.xdp` **bez zmian** (nadal v1–v4); zmieniona wyłącznie **stopka pliku wykonawczego** (dodany znacznik `XDPEXE02`) – patrz §6b |
| Skrypty/testy | `selftest.cjs` bez sekcji o kluczu | sekcja **„klucz uruchomienia patcha”** (15 asercji) + kontrola obecności `XDPEXE02`/`MakeKey`/`ResolveKeyPatch` w `XdpLite.cs` |

Zweryfikowane w tym środowisku (Linux, xdelta3 3.0.11 pobrany do testów): **`npx tsc --noEmit`** (czysto),
**`npm run build`** (interfejs pełnej wersji zbudowany, `dist/index.html`), **`node scripts/selftest.cjs`** – **WSZYSTKIE TESTY OK**
(cały rdzeń, wszystkie wcześniejsze scenariusze + nowa sekcja o kluczu, lint skryptów `.bat/.ps1`, kontrole Lite/Mini).
Wersja pakietu: **1.8.0** (`npm version 1.8.0 --no-git-tag-version` – `package.json` nie edytowany ręcznie).
**Nie zweryfikowano** (brak Windows/.NET SDK w środowisku): faktyczna kompilacja `csc.exe`, uruchomienie WinForms, `bash scripts/litetest/run.sh`
oraz praca `IFileOpenDialog` – na Windows uruchom `build-lite.bat` (opcja 3/`both`) i sprawdź: budowę obu wariantów, ikonę pliku i okna,
przycisk „Wybierz…”, a potem **klucz**: „Buduj patch” → rodzaj „Klucz .exe” → dwa pliki (`.xdp` + `-klucz.exe`) → dwuklik na kluczu → wskazanie folderu z oryginałem → wynik zgodny bajt-w-bajt.

Pomysły na dalszy rozwój: tryb CLI w Lite (`/root:`, `/out:`, `/run`), podpisanie EXE, klasyczne pliki `.xdelta`, własna ikona dla plików `.xdp` (skojarzenie w rejestrze).

## 16. Przegląd obecnej budowy (audyt przy wersji 1.9.0) – „nie da się zbudować Lite i Mini” + oryginał jako plik

Zakres: cały folder **`9/`** repozytorium `danerx77/xd` (`electron/core/*`, `main.cjs`/`preload.cjs`, `src/`, `lite/XdpLite.cs`, `build.bat`, `build-lite.bat`, `run.bat`, `scripts/*`, `electron-builder.yml`, `AGENTS.md`).
Zasada: **nic nie budowano od nowa** – wszystkie pliki (w tym `.bat`, `.ps1`, `XdpLite.cs`, rdzeń Electron, interfejs React, ikony) zostały zachowane; poprawki są punktowe.

Zgłoszony objaw (`build.bat` → 4, „WSZYSTKIE TRZY”): kroki 1–3 (npm, xdelta3, Vite) przechodzą, a krok Lite kończy się `[BLAD] Kompilacja wersji LITE MINI … nie powiodla sie`.

| Obszar | Stan zastany | Decyzja / zmiana w 1.9.0 |
|---|---|---|
| `lite/XdpLite.cs` → `Engine.ReadKey` (wiersz ~863) | `fs.Read(buf, got, payloadLen - got)` – `payloadLen` to `long`, a `Stream.Read` chce `int` (**CS1502/CS1503**) | `(int)(payloadLen - got)` |
| `lite/XdpLite.cs` → `Engine.MakeKey` (wiersz ~1005) | statyczna metoda wołała instancyjne `HashFileMulti` (używa `Check()`/anulowania) (**CS0120**) | nowa statyczna `Engine.Sha256OfFile(file)` (bez anulowania/postępu) |
| Dlaczego błąd przeszedł do użytkownika | audyt 1.8.0 zapisał „Nie zweryfikowano: kompilacja `csc.exe`” – kod 1.8.0 nie był kompilowany nigdzie | **`scripts/litetest/compile.sh`** kompiluje cały `XdpLite.cs` (Lite + Mini, C# 5, WinForms, `Shim.cs`) i jest wołany przez `run.sh`; na kodzie 1.8.0 pokazuje dokładnie te dwa błędy |
| Stosowanie patcha – oryginał | tylko **folder** (rdzeń: `assertDir`; Lite: `Directory.Exists`; UI: `PathPicker kind="folder"`) | folder **albo plik**: `apply.resolveRoot`, `matchSingleFile`, `rootIsFile`; Lite: `MatchSingleFile`, `rootFileAbs`, przyciski „Folder…”/„Plik…”; pełna wersja: `PathPicker kind="any"` (§7 pkt 0) |
| Trzy rodzaje patcha (delta / bez oryginału / klucz `.exe`) | budowa i stosowanie działały na folderach i parach plików; „Bez oryginału” tylko z folderu | stosowanie każdego rodzaju (także przez samodzielny `.exe` i klucz) działa na **folderze i na pliku**; „Bez oryginału” przyjmuje folder lub plik (`analyzeStandalone` już to obsługiwał) |
| Ochrona danych | – | wynik nie może nadpisać wskazanego pliku-oryginału w trybie „nowy folder” (`isRootFile`/`IsRootFile`); „w miejscu” robi kopię w `_xdp_backup` obok pliku |
| `build.bat` / `build-lite.bat` / `run.bat` / `scripts/build-lite.ps1` | kompletne, przechodzą lint w `selftest.cjs` (CRLF, ASCII, bez gołego `find`, poprawny `/resource`) | **bez zmian** – błąd leżał w C#, nie w skryptach; po poprawce `build.bat` → 4 ma zbudować wszystkie trzy EXE |
| Format `.xdp` i stopki `.exe` | v1–v4, `XDPEXE01`/`XDPEXE02` | **bez zmian** (zgodność wsteczna w obie strony) |
| Dokumentacja | opisywała 1.8.0 (`8/`) | zaktualizowana: §1, §2, §3 (testy, `compile.sh`), §4 (IPC), §7 (pkt 0), §8, §9, §10, §11, ten audyt; folder `8/` → `9/` |

Zweryfikowane w tym środowisku (Linux, xdelta3 3.1.0 zbudowany ze źródeł, .NET SDK 8): **`bash scripts/litetest/compile.sh`** (Lite i Mini – bez błędów i ostrzeżeń),
**`node scripts/selftest.cjs`** – **WSZYSTKIE TESTY OK** (w tym nowa sekcja „oryginał jako pojedynczy plik”), **`bash scripts/litetest/run.sh`** i **`APPLY_ONLY=1 bash scripts/litetest/run.sh`** – **WSZYSTKIE TESTY LITE OK**
(silnik Lite zgodny bajt-w-bajt z rdzeniem Node, także dla pliku jako oryginału: `.xdp`, klucz `.exe`, samodzielny `.exe`, „w miejscu”, inna nazwa pliku), `npx tsc --noEmit` (czysto), `npm run build` (interfejs pełnej wersji).
**Nie zweryfikowano** (brak Windows): faktyczne uruchomienie `csc.exe` z .NET Framework 4.x i okna WinForms. Na Windows uruchom `build.bat` → 4 (albo `build-lite.bat` → both) i sprawdź: trzy pliki w `release\\`,
okno Lite/Mini → krok 2 z przyciskami „Folder…” i „Plik…”, zastosowanie patcha na pojedynczym pliku (`.xdp`, `-klucz.exe` i samodzielny `.exe`).

Pomysły na dalszy rozwój: tryb CLI w Lite (`/root:`, `/out:`, `/run`), podpisanie EXE, klasyczne pliki `.xdelta`, własna ikona dla `.xdp`, zastosowanie patcha wieloplikowego do kilku zaznaczonych plików naraz.

## 17. Wersje Rust (od 1.12.0) – architektura

**Zasada przeniesienia:** nic nie zostało usunięte ani zbudowane od zera po stronie Electron/React/C#; katalog `rust/` jest **addytywny** i zawiera pełną reimplementację wszystkich trzech wersji
(Pełna, Lite, Lite Mini) oraz rdzenia (`electron/core/*.cjs` + `Engine` z `XdpLite.cs`). Wszystkie trzy wersje to **jeden crate** (`xdelta-folder-patcher`, biblioteka `xdp` + 4 pliki wykonywalne).

```
rust/
├── Cargo.toml          ← crate; cecha `gui` (domyślna: eframe 0.31 + rfd 0.15); bez niej tylko biblioteka + CLI (`--no-default-features`); profil release: thin LTO, strip
├── build.rs, app.rc    ← (1.12.1) build.rs: kopiuje ikonę okna do OUT_DIR (include_bytes w ui/mod.rs) i – tylko na Windows – generuje app_gen.rc z szablonu app.rc (ikona .ico + VERSIONINFO z Cargo.toml) i osadza (embed-resource); brak ikon NIE przerywa budowy
├── assets/             ← (1.12.1) icon-128.png (okno) + icon.ico (.exe) – kopie plików z build/ i lite/, żeby crate był samowystarczalny
├── src/
│   ├── lib.rs          ← moduły + APP_VERSION (z Cargo.toml – ma być równa package.json)
│   ├── error.rs        ← Error { Cancelled | Msg(String) }, makro bail!
│   ├── ctx.rs          ← Ctx: anulowanie (AtomicBool), postęp (co ~80 ms), dziennik – odpowiednik `createContext` z util.cjs
│   ├── util.rs         ← walk (skan folderów), Ignore (glob `* ** ?`), safe_join, move_file, work dir, fmt_size, DEFAULT_IGNORE
│   ├── checksum.rs     ← CRC-32/MD5/SHA-1/SHA-256/SHA-512 w jednym przebiegu, listy sum (GNU/BSD/SFV), compute/verify_one/verify_list
│   ├── vcdiff.rs       ← WŁASNY koder i dekoder VCDIFF (RFC 3284) – patrz niżej
│   ├── xdelta.rs       ← encode/decode plików; opcjonalny zewnętrzny xdelta3 tylko do delt z kompresją wtórną (flaga -a dla ≥ 3.3.0)
│   ├── matcher.rs      ← dopasowanie po strukturze (§5) – dokładny port `match.cjs` (głosowanie przesunięcia prefiksu)
│   ├── lock.rs         ← opis oryginału: scan / verify / describe (§6c) – port `lock.cjs`
│   ├── exe.rs          ← stopki XDPEXE01/03 (+02 → błąd), make_exe, extract_payload, find_stub – port `exe.cjs`
│   ├── patchfile.rs    ← manifest (serde, camelCase, zgodny z Node/C#), write_patch (ZIP: manifest deflate, d/ store lub deflate, a/ deflate), open_patch (+ SubFile: ZIP w środku .exe)
│   ├── build.rs        ← BuildOptions (normalized), analyze (foldery / para plików / bez oryginału, wykrywanie „bez zmian”), run – port `build.cjs`
│   ├── apply.rs        ← inspect, resolve_root (folder|plik), plan, analyze, verify_original, run, verify_patch, patch_hashes – port `apply.cjs`
│   ├── settings.rs     ← %APPDATA%\XDeltaFolderPatcher\settings.json (motyw, ostatnie ścieżki)
│   ├── ui/             ← egui: mod.rs (Variant, Job – jedno zadanie naraz w wątku, motyw, panel postępu i dziennika), apply_tab.rs, build_tab.rs, checksum_tab.rs
│   └── bin/            ← xdp.rs (CLI), xdp_full.rs, xdp_lite.rs, xdp_mini.rs (`windows_subsystem = "windows"` w release)
├── tests/roundtrip.rs  ← przepływy: delta + struktura romfs/exefs, w miejscu + kopia, oryginał jako plik, para plików, bez oryginału, oryginał-klucz, `.exe` + stopka, identyczne pliki, anulowanie, zgodność z prawdziwym xdelta3 (gdy dostępny)
└── examples/vcd.rs     ← pomocnik: `vcd enc|dec` (testy zgodności z `xdelta3` z linii poleceń)
```

### Własny silnik VCDIFF (`vcdiff.rs`)
- **Dekoder:** nagłówek `D6 C3 C4 00`, wskaźnik nagłówka (kompresja wtórna / własna tablica kodów / dane aplikacji), okna ze źródłem (`VCD_SOURCE`), **suma Adler-32 okna** (rozszerzenie xdelta3, flaga `0x04` – 4 bajty BE po `addr_len`),
  domyślna tablica kodów z RFC 3284 §5.6, cache adresów (near 4 / same 3), COPY nakładające się. Strumieniowo (okno po oknie), segment źródła czytany z pliku (`seek`). Brak: `VCD_TARGET`, własna tablica, kompresja wtórna → czytelny błąd
  (kompresja wtórna → `xdelta.rs` próbuje zewnętrznego `xdelta3`, jeśli delta ≤ 4 MiB w pamięci przechwytu).
- **Koder:** okna docelowe po 8 MiB (jak `-W` xdelta3), segment źródła ≤ `srcWindowMB` (domyślnie 64 MB; przy większym źródle – okno wokół proporcjonalnej pozycji, wyrównane do 4 KiB), indeks haszowy bloków 16 B źródła (krok zależny od poziomu 1–9: 32…1)
  + indeks celu (dopasowania do samego siebie, w tym powtórzenia/zera), rozszerzanie dopasowań w przód i w tył, instrukcje ADD/COPY z kodami o małych rozmiarach i adresowaniem SELF/HERE/NEAR/SAME. Poziom 0 = same ADD. Sumy Adler-32 okien włączone, gdy opcja `checksum` (domyślnie tak).
  Delty są zapisywane w ZIP **deflate** (zamiast kompresji wtórnej xdelta), chyba że `secondary = none` albo poziom 0; `patchSize` = rozmiar surowej delty, `entrySha256` = suma surowej delty.
- **Zgodność (sprawdzona z xdelta3 3.0.11):** delty Rust dekoduje `xdelta3 -d`; delty `xdelta3 -S none` (z i bez `-n`) dekoduje Rust natywnie; delty z domyślną kompresją wtórną – przez zewnętrzny `xdelta3`.
- Wydajność (Linux, release): 120 MB plik z 200 punktowymi zmianami → budowa ≈ 3 s, delta 20 KB, stosowanie ≈ 1,5 s.

### Interfejs (`ui/`)
- Jedna aplikacja, `Variant::{Full, Lite, Mini}`: **Pełna** – zakładki „Zastosuj patch”, „Buduj patch”, „Sumy kontrolne”, podgląd dopasowania (tabele z wyszukiwaniem, filtrami statusów, zaznaczaniem plików, „pokaż więcej”);
  **Lite** – „Zastosuj” + „Buduj” (bez podglądu i sum); **Mini** – tylko „Zastosuj”, krótkie etykiety (`t(pełna, krótka)`), bez opisów.
- Wspólne dla wszystkich: motyw jasny/ciemny (zapamiętywany), drag & drop (patch / oryginał / folder wyjściowy), „Wyczyść wszystko”, pasek postępu + „Anuluj”, dziennik z kopiowaniem, status oryginału pod polem „Oryginał”
  (`verify_original`, automatycznie po zmianie ścieżek), „Sprawdź patch” z sumami, „Zapisz jako .exe…”, tryb „wbudowany” (program ma dopisany patch: pole patcha zablokowane, tytuł z nazwą patcha, brak zakładki „Buduj”).
- Zadania: `Job::start` uruchamia funkcję w wątku i odsyła wynik kanałem `mpsc` (jedno zadanie naraz); anulowanie = `Ctx::cancel`. Okna plików: `rfd` (na Windows natywne okna systemowe, w tym normalny wybór folderu).
- Czcionki: domyślne egui + na Windows dołączane `segoeui.ttf` i `seguisym.ttf` (znaki ✓ ✗ Δ).

### Różnice względem wersji Node/C# (świadome)
1. Silnik delt wbudowany (patrz wyżej); w manifeście pole `xdelta` = `xdp-vcdiff-rust <wersja>`. Odczyt jest zgodny z poprzednimi wersjami i odwrotnie (v1–v5).
2. Stub samodzielnego patchera = własny program (kopia `current_exe` bez dopisanego patcha). Pełna wersja nie potrzebuje `bin\XdpLite.exe`.
3. Brak plików tymczasowych `%TEMP%\xdp-embedded-*.xdp` – patch w `.exe` czytany w miejscu (`SubFile`), jak od 1.5.0 w Node/C#.
4. Kopia zapasowa w trybie „w miejscu”: `<root>/_xdp_backup/<RRRRMMDD-GGMMSS>/…` (jak dotąd). Weryfikacja zapisanych plików wszystkimi sumami z patcha – domyślnie włączona (`verifyWritten`).
5. Ustawienia: `settings.json` (motyw + ostatnie ścieżki) w `%APPDATA%\XDeltaFolderPatcher\` (Lite w C# używał `settings.ini`).

## 18. Przegląd obecnej budowy (audyt przy wersji 1.12.0) – przegląd całego projektu `14/` i przeniesienie do Rust

Zakres: cały folder **`14/`** repozytorium `danerx77/xd` (`electron/core/*` łącznie z `lock.cjs`, `main.cjs`/`preload.cjs`, `src/`, `lite/XdpLite.cs`, `build.bat`, `build-lite.bat`, `run.bat`, `scripts/*`, `electron-builder.yml`, `AGENTS.md`).
Zasada: **nic nie budowano od nowa** – zachowano wszystkie pliki (w tym `.bat`, `.ps1`, `XdpLite.cs`, Electron, React, ikony, `bin/xdelta3.version`); Rust dodano obok.

| Obszar | Stan zastany (1.11.0 w kodzie) | Decyzja / zmiana w 1.12.0 |
|---|---|---|
| Dokumentacja | `AGENTS.md` opisywał **1.9.0** (stan kodu: 1.11.0): brak 1.10.0 i 1.11.0 w dzienniku, brak `lock.cjs` i `manifest.lock` (v5), nieaktualny 3. rodzaj patcha („klucz” `XDPEXE02`), nieaktualna lista IPC, folder `9/` | zsynchronizowano: nagłówek, §1 (nota „Stan 1.10.0+”), §2, §3, §4 (IPC), §6/§6b/§6c, §7, §9, §10, §11 (1.10.0–1.12.0), §14, §17, §18; folder `14/` |
| 3 rodzaje patcha | delta / bez oryginału / **„oryginał inny + zmodyfikowane pliki”** (tylko `.xdp`, `lock` w manifeście v5; opcje `makeLocked`, `lockMethod`) | zachowane 1:1 w Rust (`build.rs`, `lock.rs`, `apply.rs`), z testem „zły oryginał = zero zmian na dysku” |
| Stopki `.exe` | `XDPEXE01` zapis/odczyt, `XDPEXE03` tylko odczyt, `XDPEXE02` → błąd | tak samo w `exe.rs` (test z syntetycznym plikiem `XDPEXE02`) |
| Silnik delt | zewnętrzny `xdelta3.exe` 3.3.0 (pobierany; `-a`; ścieżki ASCII) – główna przyczyna problemów z budową Lite/Mini i zależności od Windows | w Rust wbudowany VCDIFF; zewnętrzny `xdelta3` tylko opcjonalnie (delty z kompresją wtórną) |
| Wersje programu | Electron (duży), WinForms Lite i Mini (C#, kompilacja `csc.exe`) | dodane trzy odpowiedniki w Rust (jeden kod, `Variant`), CLI `xdp`; stare zostają |
| Skrypty | `build.bat` (full/lite/mini/all), `build-lite.bat`, `run.bat`, `build-lite.ps1` | bez zmian w logice; **nowe** `build-rust.bat`, `run-rust.bat`; `build.bat` ma tryb `rust` ([5]); lint `.bat` w `selftest.cjs` obejmuje nowe pliki |
| Testy | `scripts/selftest.cjs` (Node), `scripts/litetest/*` (.NET) | zostają; **nowe** `rust/` : 9 testów jednostkowych (VCDIFF, sumy, glob, dopasowanie, safe_join) + 9 testów przepływów + zgodność z xdelta3 |
| Wersje | `package.json` 1.11.0 | **1.12.0** (`npm version`), `rust/Cargo.toml`, `rust/app.rc` |
| Piaskownica webowa | szablon Next.js bez treści projektu | strona opisowa + pobranie ZIP + `AGENTS.md` (§14) |

Zweryfikowane w tym środowisku (Linux, Rust stable, xdelta3 3.0.11 pobrany do testów zgodności):
**`cargo test --no-default-features`** – 18 testów OK (w tym zgodność z prawdziwym `xdelta3` w obie strony i zapasowy dekoder przez zewnętrzny `xdelta3`); **`cargo check --all-targets`** (GUI) – czysto;
**`cargo check --target x86_64-pc-windows-gnu --all-targets`** – czysto (kod okien kompiluje się dla Windows); kompilacja `xdp-full` i `xdp` (debug/release) i test wydajności 120 MB (budowa ≈ 3 s, stosowanie ≈ 1,5 s, wynik bajt-w-bajt).
**Nie zweryfikowano** (brak ekranu i Windows): faktyczne uruchomienie okien egui, natywne okna `rfd`, osadzenie ikony przez `app.rc` (`embed-resource` wymaga `rc.exe`/`windres` – brak zasobu nie przerywa budowy), SmartScreen/antywirusy dla niepodpisanych `.exe`.
Na Windows uruchom `build-rust.bat test`, potem `build-rust.bat` i sprawdź: okno wyboru folderu, przeciąganie plików, motyw, zastosowanie patcha z `.xdp` zbudowanego Electronem/Lite oraz odwrotnie, samodzielny `.exe` (dwuklik), 3. rodzaj patcha z oryginałem-kluczem.

Pomysły na dalszy rozwój: kompresja wtórna (LZMA) w koderze Rust, tryb `--json` w CLI, skojarzenie plików `.xdp` w rejestrze, podpis cyfrowy `.exe`, „klasyczne” pojedyncze pliki `.xdelta`.

## 19. Przegląd obecnej budowy (audyt przy wersji 1.12.1) – „nie mogę zbudować” wersji Rust

Zakres: cały folder **`1/`** repozytorium `danerx77/xdrust` (aplikacja Next.js w `1/src`, program w `1/xdelta-patcher/`: `electron/core/*`, `src/`, `lite/XdpLite.cs`, `rust/`, `build.bat`, `build-lite.bat`, `build-rust.bat`, `run.bat`, `run-rust.bat`, `scripts/*`, `electron-builder.yml`, `AGENTS.md`)
oraz porównanie ze starszym projektem `danerx77/xd` → `14/` (Electron + C#, bez `rust/`, ma za to pliki binarne). Zasada: **nic nie budowano od nowa** – zachowano wszystkie pliki, `.bat`, `.ps1`, C#, Electron, React; układ folderów jak w `xdrust/1`.

Zgłoszony objaw (`run-rust.bat` / `build-rust.bat`):
```
error: couldn't read `src\ui\../../../build/icon-128.png`: System nie może odnaleźć określonej ścieżki. (os error 3)
   --> src\ui\mod.rs:272:17
could not compile `xdelta-folder-patcher` (lib) due to 1 previous error
```

| Obszar | Stan zastany | Decyzja / zmiana w 1.12.1 |
|---|---|---|
| `rust/src/ui/mod.rs` → `load_icon` | `include_bytes!("../../../build/icon-128.png")` – twardy błąd kompilacji, gdy pliku brak | ikona z `OUT_DIR` (kopiuje `build.rs`); pusty plik → okno bez ikony, kompilacja przechodzi |
| Brakujące pliki binarne w `xdrust/1/xdelta-patcher` | brak `build/icon.png`, `build/icon-128.png`, `lite/icon.ico` (są w `xd/14`: `build/icon.png`, `lite/icon.ico`) | przywrócone z `xd/14`; `icon-128.png` wygenerowany (128×128) z `icon.png`; kopie w `rust/assets/` |
| `rust/build.rs` / `rust/app.rc` | `app.rc` na sztywno odwoływał się do `../lite/icon.ico` i miał wpisaną wersję `1,12,0,0`; błąd rc był połykany bez śladu | `app.rc` = szablon, `build.rs` generuje `app_gen.rc` (ikona z `assets/` lub `lite/`, wersja z Cargo); ostrzeżenia `cargo:warning` zamiast cichego braku |
| `Cargo.toml` | brak `rust-version` (zależności wymagają Rust ≥ 1.89) – przy starym Rust mylące błędy | `rust-version = "1.89"`; `.bat` podpowiadają `rustup update stable` |
| `.bat` | `build.bat` (menu 1–5), `build-lite.bat`, `build-rust.bat`, `run.bat`, `run-rust.bat` – kompletne, CRLF, ASCII | **zachowane**; tylko wskazówka w `:fail` (`build-rust.bat`, `run-rust.bat`) |
| Wersje programu | Electron/React (pełna), C# Lite i Mini, Rust Full/Lite/Mini + CLI `xdp` | bez zmian funkcjonalnych (format `.xdp` v1–v5, stopki `.exe` – bez zmian) |
| Testy | `selftest.cjs`, `litetest/*`, `rust/tests/roundtrip.rs` | + sekcja w `selftest.cjs`: zasoby Rust i zgodność wersji |
| Piaskownica webowa | pusty szablon Vite | korzeń = podgląd interfejsu (kopia `1/xdelta-patcher/src`, atrapa `mock.ts`) – §14 |

Zweryfikowane w tym środowisku (Linux, Rust 1.101 stable): **`cargo check --all-targets`** (GUI) – czysto; **`cargo check --target x86_64-pc-windows-gnu --all-targets`** – czysto;
**`cargo test --release --no-default-features`** – 9 testów przepływów OK (+ testy jednostkowe biblioteki); **kompilacja bez katalogów `build/`, `rust/assets/` i bez `lite/icon.ico`** (symulacja błędu użytkownika) – przechodzi z ostrzeżeniem;
kontrole nowej sekcji `selftest.cjs` dotyczącej Rust – OK; `npx tsc --noEmit` i `npm run build` interfejsu (korzeń piaskownicy) – OK.
**Nie zweryfikowano** (brak Windows i ekranu): uruchomienie okien egui, osadzenie ikony `.exe` przez `rc.exe`/`windres`. Na Windows: `build-rust.bat test`, potem `build-rust.bat` – pliki w `release\\XDelta-*-Rust.exe`.

**Jeśli ponownie „nie można zbudować”:** (1) `rustc --version` ≥ 1.89 (`rustup update stable`); (2) na Windows potrzebne są Visual Studio Build Tools (C++); (3) po wgraniu na GitHub sprawdź, czy są pliki binarne: `build/icon.png`, `lite/icon.ico`, `rust/assets/*` (nie są wymagane do kompilacji, ale dają ikony);
(4) `cd rust && cargo clean` po przeniesieniu folderu.

Pomysły na dalszy rozwój: kompresja wtórna (LZMA) w koderze Rust, tryb `--json` w CLI, skojarzenie `.xdp` w rejestrze, podpis cyfrowy `.exe`, GitHub Actions budujące `release\\*.exe` dla Windows.
