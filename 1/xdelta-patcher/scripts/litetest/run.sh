#!/usr/bin/env bash
# Test silnika wersji Lite (lite/XdpLite.cs) pod Linuksem/macOS: .NET 8 SDK + xdelta3 (XDELTA3_PATH albo w PATH).
# Kompiluje tylko klase Engine (bez WinForms) w trybie C# 5 i porownuje wyniki bajt-w-bajt z folderem zmodyfikowanym.
#   XDELTA3_PATH=/sciezka/xdelta3 bash scripts/litetest/run.sh
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
T="${TMPDIR:-/tmp}/xdp-lite-test"
XD="${XDELTA3_PATH:-$(command -v xdelta3)}"
export XDELTA3_PATH="$XD" XDP_XDELTA3="$XD" DOTNET_CLI_TELEMETRY_OPTOUT=1 DOTNET_NOLOGO=1

echo "> kompilacja calego XdpLite.cs (C# 5, WinForms): Lite + Mini"
bash "$HERE/compile.sh"

W="$T/engine"; mkdir -p "$W"
awk '/interfejs ───/{exit} {print}' "$ROOT/lite/XdpLite.cs" | grep -v "System.Windows.Forms\|System.Drawing" > "$W/Engine.cs"
echo "}" >> "$W/Engine.cs"
cp "$HERE/Shim.cs" "$HERE/Test.cs" "$W/"
cat > "$W/engine.csproj" <<'X'
<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup><OutputType>Exe</OutputType><TargetFramework>net8.0</TargetFramework><LangVersion>5</LangVersion><ImplicitUsings>disable</ImplicitUsings><Nullable>disable</Nullable><StartupObject>XdpLite.TestMain</StartupObject><NoWarn>CA1416</NoWarn></PropertyGroup>
</Project>
X
(cd "$W" && dotnet build -c Release ${APPLY_ONLY:+-p:DefineConstants=APPLY_ONLY} -o "$W/out" 2>&1 | grep -E "error|Build succeeded" | sort -u)

node "$HERE/gen.cjs" "$T/fx"
FX="$T/fx"; M="$FX/mod/MojaGra"; RUN="dotnet $W/out/engine.dll"
fail() { echo "BLAD TESTU: $1"; exit 1; }

echo "> nowy folder"
rm -rf "$FX/out"; (cd "$T" && $RUN "$FX/patch.xdp" "$FX/orig" "$FX/out" folder | tail -3)
for f in romfs/bin/appli/x.arc romfs/bin/same.bin romfs/bin/zażółć.dat exefs/main.npdm; do
  cmp "$FX/out/MojaGra/$f" "$M/$f" || fail "$f"; echo "  ok  - $f"
done
[ ! -e "$FX/out/MojaGra/bin" ] || fail "powstal folder bin/ obok romfs/"

echo "> w miejscu + kopia zapasowa"
rm -rf "$FX/ip"; cp -r "$FX/orig" "$FX/ip"; (cd "$T" && $RUN "$FX/patch.xdp" "$FX/ip" x inplace | tail -1)
cmp "$FX/ip/bin/appli/x.arc" "$M/romfs/bin/appli/x.arc" || fail "inplace"; echo "  ok  - plik zalatany w miejscu"
ls "$FX/ip/_xdp_backup"/*/bin/appli/x.arc >/dev/null || fail "brak backupu"; echo "  ok  - backup"

echo "> folder wyjsciowy wewnatrz folderu glownego (dwa uruchomienia, bez dubli)"
rm -rf "$FX/o2"; cp -r "$FX/orig" "$FX/o2"
for i in 1 2; do (cd "$T" && $RUN "$FX/patch.xdp" "$FX/o2" "$FX/o2/out" folder | tail -1 | grep -q "failed=0 ") || fail "uruchomienie $i"; done
echo "  ok  - 2 uruchomienia"
echo "> samodzielny patcher .exe (stopka zgodna z rdzeniem Node)"
XDP_LITE_STUB="$T/fake-stub.exe" node -e "
const fs=require('fs');const core=require('$ROOT/electron/core/index.cjs');
fs.writeFileSync('$T/fake-stub.exe',Buffer.concat([Buffer.from('MZ'),Buffer.alloc(4000,7)]));
core.exe.makeExe({patchFile:'$FX/patch.xdp',outFile:'$T/node.exe'}).then(()=>process.exit(0),e=>{console.error(e);process.exit(1)});"
rm -f "$T/lite.exe"
(cd "$T" && $RUN --selfcheck "$T/node.exe" "$FX/patch.xdp" "$T/lite.exe" | tail -1 | grep -q "SELFCHECK ok") || fail "stopka .exe (Lite czyta plik z Node albo odwrotnie)"
node -e "
const core=require('$ROOT/electron/core/index.cjs');
core.exe.readFooter('$T/lite.exe').then(f=>{if(!f||f.payloadLen!==require('fs').statSync('$FX/patch.xdp').size)process.exit(1)},()=>process.exit(1));" || fail "Node nie czyta stopki z pliku zrobionego przez Lite"
echo "  ok  - stopka .exe: Node <-> Lite"
echo "> sumy: zgodnosc Lite <-> Node (CRC-32, MD5, SHA-1, SHA-256, SHA-512)"
HF="$FX/mod/MojaGra/romfs/bin/appli/x.arc"
LITE_H="$(cd "$T" && $RUN --hash "$HF" crc32,md5,sha1,sha256,sha512 | sort)"
NODE_H="$(node -e "
const C=require('$ROOT/electron/core/checksum.cjs');
C.hashFile('$HF',C.ALL).then(h=>{for(const k of Object.keys(h))console.log('HASH '+k+' '+h[k]);});" | sort)"
[ "$LITE_H" == "$NODE_H" ] || fail "sumy Lite != Node"
echo "  ok  - 5 algorytmow identycznych w Lite i Node"

echo "> integralnosc patcha (Lite)"
(cd "$T" && $RUN --verify "$FX/patch.xdp" | tail -1 | grep -q "bad=0") || fail "verify poprawnego patcha"
node -e "
const fs=require('fs');const b=fs.readFileSync('$FX/patch.xdp');
const core=require('$ROOT/electron/core/index.cjs');
core.apply.inspect('$FX/patch.xdp').then(async i=>{
  const pf=require('$ROOT/electron/core/patchfile.cjs');const p=await pf.openPatch('$FX/patch.xdp');
  const d=i.files.find(f=>f.type==='delta');const m=p.manifest.files.find(f=>f.path===d.path);
  const rs=await p.openStream(m.entry);const ch=[];for await(const c of rs)ch.push(c);p.close();
  const buf=Buffer.concat(ch);const at=b.indexOf(buf);b[at+Math.floor(buf.length/2)]^=0xff;fs.writeFileSync('$FX/broken.xdp',b);});"
VB="$(cd "$T" && $RUN --verify "$FX/broken.xdp" | tail -1 || true)"; [ "$VB" == "VERIFY checked=4 bad=1 legacy=0" ] || fail "verify uszkodzonego patcha: $VB"
echo "  ok  - poprawny: bad=0, uszkodzony: bad=1"

echo "> patch wbudowany w .exe czytany w miejscu (bez %TEMP%)"
BEFORE=$(ls "${TMPDIR:-/tmp}" | grep -c -E "XDeltaPatcherLite|xdp-embedded" || true)
(cd "$T" && $RUN --verify "$T/node.exe" | tail -1 | grep -q "bad=0") || fail "verify .exe"
rm -rf "$FX/out-exe"; (cd "$T" && $RUN "$T/node.exe" "$FX/orig" "$FX/out-exe" folder | tail -1 | grep -q "failed=0 ") || fail "apply z .exe"
cmp "$FX/out-exe/MojaGra/romfs/bin/appli/x.arc" "$M/romfs/bin/appli/x.arc" || fail "wynik z .exe"
AFTER=$(ls "${TMPDIR:-/tmp}" | grep -c -E "XDeltaPatcherLite|xdp-embedded" || true)
[ "$BEFORE" == "$AFTER" ] || fail "cos wypakowano do TEMP"
[ ! -e "$FX/out-exe/MojaGra/.xdp-work-"* ] 2>/dev/null || true
ls -d "$FX/out-exe"/.xdp-work-* >/dev/null 2>&1 && fail "zostal folder roboczy (xdelta3.exe) po pracy"
echo "  ok  - apply z .exe: wynik zgodny, nic w TEMP, brak folderu roboczego po pracy"

echo "> patch bez oryginalu (tylko zmodyfikowane pliki): Node -> Lite, wykrywanie wymagan"
rm -rf "$T/solo"; mkdir -p "$T/solo"
node -e "
const core=require('$ROOT/electron/core/index.cjs');
const ctx=()=>core.createContext({onLog(){},onProgress(){}});
core.build.run({modifiedDir:'$M',originalDir:'',outFile:'$T/solo/node.xdp',options:{standalone:true,includeRootFolder:true}},ctx()).then(r=>{if(!r.ok)process.exit(1)},()=>process.exit(1));" || fail "Node: budowa bez oryginalu"
(cd "$T" && $RUN --needs "$T/solo/node.xdp" | grep -q "original=False standalone=True") || fail "Lite: patch Node bez oryginalu powinien byc wykryty jako niewymagajacy oryginalu"
(cd "$T" && $RUN --needs "$FX/patch.xdp" | grep -q "original=True") || fail "Lite: zwykly patch powinien wymagac oryginalu"
(cd "$T" && $RUN --verify "$T/solo/node.xdp" | tail -1 | grep -q "bad=0") || fail "verify patcha bez oryginalu"
rm -rf "$T/solo/out"; (cd "$T" && $RUN "$T/solo/node.xdp" - "$T/solo/out" folder | tail -1 | grep -q "failed=0 ") || fail "Lite: stosowanie bez folderu glownego"
for f in romfs/bin/appli/x.arc romfs/bin/same.bin exefs/main.npdm; do cmp "$T/solo/out/MojaGra/$f" "$M/$f" || fail "solo Node->Lite: $f"; done
echo "  ok  - Node -> Lite: brak folderu glownego, wynik zgodny, wykryto 'nie wymaga oryginalu'"
echo "> oryginal = pojedynczy PLIK (1.9.0): delta .xdp, plik wykonawczy .exe, w miejscu, inna nazwa"
XF="$FX/orig/bin/appli/x.arc"
rm -rf "$FX/of"; (cd "$T" && $RUN "$FX/patch.xdp" "$XF" "$FX/of" folder | tail -1 | grep -q "patched=1 .*failed=0 ") || fail "Lite: oryginal jako plik (.xdp)"
cmp "$FX/of/MojaGra/romfs/bin/appli/x.arc" "$M/romfs/bin/appli/x.arc" || fail "Lite: wynik z pliku .xdp"
echo "  ok  - .xdp + plik: x.arc zalatany bajt-w-bajt"
echo "> 3. rodzaj patcha (1.10.0): .xdp z opisem oryginalu w manifescie (+ stary .exe XDPEXE03): Node -> Lite"
mkdir -p "$T/lk"
XDP_LITE_STUB="$T/fake-stub.exe" node -e "
const core=require('$ROOT/electron/core/index.cjs');
const ctx=()=>core.createContext({onLog(){},onProgress(){}});
(async()=>{
 const a=await core.build.run({modifiedDir:'$M',originalDir:'$FX/orig',outFile:'$T/lk/node.xdp',options:{makeLocked:true,includeRootFolder:true}},ctx());
 if(!a.ok||!a.locked) throw new Error('Node: makeLocked');
 const b=await core.build.run({modifiedDir:'$M',originalDir:'$FX/orig',outFile:'$T/lk/node-size.xdp',options:{makeLocked:true,lockMethod:'size',includeRootFolder:true}},ctx());
 if(!b.ok||!b.locked) throw new Error('Node: makeLocked size');
 if(a.exeFile||b.exeFile) throw new Error('Node: 3. rodzaj nie moze tworzyc .exe');
 // XDPEXE03 (plik wykonawczy z opisem oryginalu) to juz tylko format zgodnosci wstecznej – robimy go recznie z tego samego patcha
 const L=require('$ROOT/electron/core/lock.cjs');
 for (const [x,n,m] of [['node.xdp','node.exe','sha256'],['node-size.xdp','node-size.exe','size']]) {
  const lk=await L.scan({originalPath:'$FX/orig',method:m});
  await core.exe.makeExe({patchFile:'$T/lk/'+x,outFile:'$T/lk/'+n,stub:'$T/fake-stub.exe',lock:lk});
 }
})().catch(e=>{console.error(e);process.exit(1)});" || fail "Node: budowa pliku wykonawczego z opisem oryginalu"
rm -rf "$FX/lk-ok"; (cd "$T" && $RUN "$T/lk/node.exe" "$FX/orig" "$FX/lk-ok" folder | tail -2 | grep -q "failed=0 ") || fail "Lite: plik wykonawczy (Node) + dobry oryginal"
for f in romfs/bin/appli/x.arc romfs/bin/same.bin exefs/main.npdm; do cmp "$FX/lk-ok/MojaGra/$f" "$M/$f" || fail "Lite: wynik pliku wykonawczego: $f"; done
echo "  ok  - dobry oryginal (folder): patch zastosowany, wynik zgodny"
(cd "$T" && $RUN "$T/lk/node.exe" "$FX/orig" "$FX/lk-ok2" folder | grep -q "Oryginał zgodny") || fail "Lite: brak komunikatu o zgodnym oryginale"
rm -rf "$FX/lk-bad" "$FX/lk-bad-out"; cp -r "$FX/orig" "$FX/lk-bad"
printf 'X' | dd of="$FX/lk-bad/bin/appli/x.arc" bs=1 seek=5 conv=notrunc 2>/dev/null
OUTBAD="$(cd "$T" && $RUN "$T/lk/node.exe" "$FX/lk-bad" "$FX/lk-bad-out" folder || true)"
echo "$OUTBAD" | grep -q "ERROR Wskazany oryginał nie jest zgodny" || fail "Lite: zly oryginal powinien byc odrzucony ($OUTBAD)"
echo "$OUTBAD" | grep -q "x.arc" || fail "Lite: komunikat powinien wskazac plik x.arc"
echo "$OUTBAD" | grep -qi "klucz" && fail "Lite: komunikat nie moze wspominac o kluczu"
[ ! -e "$FX/lk-bad-out" ] || [ -z "$(ls -A "$FX/lk-bad-out" 2>/dev/null)" ] || fail "Lite: zly oryginal – nic nie mialo byc zapisane"
echo "  ok  - zly oryginal (1 bajt): odrzucony, nic nie zapisano, komunikat wskazuje plik"
(cd "$T" && $RUN "$T/lk/node.exe" - "$FX/lk-noroot" folder || true) | grep -q "ERROR Ten patcher wymaga wskazania oryginału" || fail "Lite: brak oryginalu powinien byc zgloszony"
echo "  ok  - brak oryginalu: czytelny blad"
rm -rf "$FX/lk-file"; (cd "$T" && $RUN "$T/lk/node.exe" "$XF" "$FX/lk-file" folder | tail -1 | grep -q "failed=0 ") || fail "Lite: plik wykonawczy + oryginal jako plik"
cmp "$FX/lk-file/MojaGra/romfs/bin/appli/x.arc" "$M/romfs/bin/appli/x.arc" || fail "Lite: wynik pliku wykonawczego + plik"
echo "  ok  - oryginal = pojedynczy plik: zgodny, patch zastosowany"
ALIEN="$T/lk-alien/x.arc"; mkdir -p "$T/lk-alien"; head -c 4096 /dev/urandom > "$ALIEN"
(cd "$T" && $RUN "$T/lk/node.exe" "$ALIEN" "$FX/lk-alien-out" folder || true) | grep -q "ERROR Wskazany oryginał nie jest zgodny" || fail "Lite: obcy plik powinien byc odrzucony"
echo "  ok  - obcy plik o tej samej nazwie: odrzucony"
rm -rf "$FX/lk-size-bad" "$FX/lk-size-out"; cp -r "$FX/orig" "$FX/lk-size-bad"
printf 'X' | dd of="$FX/lk-size-bad/bin/appli/x.arc" bs=1 seek=5 conv=notrunc 2>/dev/null
(cd "$T" && $RUN "$T/lk/node-size.exe" "$FX/lk-size-bad" "$FX/lk-size-out" folder | grep -q "Oryginał zgodny") || fail "Lite: metoda rozmiaru – ten sam rozmiar powinien przejsc weryfikacje"
echo "  ok  - metoda „rozmiar”: ten sam rozmiar przechodzi weryfikacje (xdelta i tak wykryje zla wersje)"
[ ! -e "$T/lk/node.exe.none" ] && [ "$(head -c 2 "$T/lk/node.xdp")" == "PK" ] || fail "3. rodzaj powinien byc zwyklym ZIP-em .xdp"
rm -rf "$FX/lkx-ok"; (cd "$T" && $RUN "$T/lk/node.xdp" "$FX/orig" "$FX/lkx-ok" folder | tail -2 | grep -q "failed=0 ") || fail "Lite: .xdp (3. rodzaj) + dobry oryginal"
for f in romfs/bin/appli/x.arc romfs/bin/same.bin exefs/main.npdm; do cmp "$FX/lkx-ok/MojaGra/$f" "$M/$f" || fail "Lite: wynik .xdp (3. rodzaj): $f"; done
(cd "$T" && $RUN "$T/lk/node.xdp" "$FX/orig" "$FX/lkx-ok2" folder | grep -q "Oryginał zgodny") || fail "Lite: .xdp – brak komunikatu o zgodnym oryginale"
rm -rf "$FX/lkx-bad-out"
OUTX="$(cd "$T" && $RUN "$T/lk/node.xdp" "$FX/lk-bad" "$FX/lkx-bad-out" folder || true)"
echo "$OUTX" | grep -q "ERROR Wskazany oryginał nie jest zgodny" || fail "Lite: .xdp – zly oryginal powinien byc odrzucony ($OUTX)"
[ ! -e "$FX/lkx-bad-out" ] || [ -z "$(ls -A "$FX/lkx-bad-out" 2>/dev/null)" ] || fail "Lite: .xdp – zly oryginal, nic nie mialo byc zapisane"
(cd "$T" && $RUN "$T/lk/node.xdp" - "$FX/lkx-noroot" folder || true) | grep -q "ERROR Ten patcher wymaga wskazania oryginału" || fail "Lite: .xdp bez oryginalu powinien zglosic blad"
echo "  ok  - .xdp z opisem oryginalu w manifescie: dobry oryginal przechodzi, zly i brak – odrzucone, nic nie zapisano"
(cd "$T" && $RUN --lockcheck "$T/lk/node.exe" "$T/lk/node.xdp" "$T/lk/lite-copy.exe" | tail -1 | grep -q "LOCKCHECK ok") || fail "stopka XDPEXE03: Lite nie czyta pliku z Node albo zapisuje inaczej"
node -e "
const core=require('$ROOT/electron/core/index.cjs');
(async()=>{const f=await core.exe.readFooter('$T/lk/lite-copy.exe');const l=await core.exe.readLock('$T/lk/lite-copy.exe');
 const o=await core.exe.readLock('$T/lk/node.exe');
 if(!f||!f.locked||f.payloadLen!==require('fs').statSync('$T/lk/node.xdp').size||JSON.stringify(l.files)!==JSON.stringify(o.files)) throw new Error('Node nie czyta pliku wykonawczego zrobionego przez Lite');})().catch(e=>{console.error(e);process.exit(1)});" || fail "Node nie czyta XDPEXE03 zrobionego przez Lite"
echo "  ok  - stopka XDPEXE03: Node <-> Lite (ten sam opis oryginalu)"
rm -rf "$FX/oe"; (cd "$T" && $RUN "$T/node.exe" "$XF" "$FX/oe" folder | tail -1 | grep -q "patched=1 .*failed=0 ") || fail "Lite: samodzielny .exe + plik"
cmp "$FX/oe/MojaGra/romfs/bin/appli/x.arc" "$M/romfs/bin/appli/x.arc" || fail "Lite: wynik z .exe + plik"
echo "  ok  - samodzielny .exe + plik"
rm -rf "$FX/ipf"; mkdir -p "$FX/ipf"; cp "$XF" "$FX/ipf/x.arc"
(cd "$T" && $RUN "$FX/patch.xdp" "$FX/ipf/x.arc" x inplace | tail -1 | grep -q "patched=1 ") || fail "Lite: w miejscu (plik)"
cmp "$FX/ipf/x.arc" "$M/romfs/bin/appli/x.arc" || fail "Lite: wynik w miejscu (plik)"
cmp "$FX/ipf"/_xdp_backup/*/x.arc "$XF" || fail "Lite: kopia zapasowa pliku"
echo "  ok  - w miejscu (plik) + kopia zapasowa obok pliku"
rm -rf "$FX/ren" "$FX/ren-out"; mkdir -p "$FX/ren"; cp "$XF" "$FX/ren/inna-nazwa.dat"
(cd "$T" && $RUN "$FX/patch.xdp" "$FX/ren/inna-nazwa.dat" "$FX/ren-out" folder | tail -1 | grep -q "patched=1 ") || fail "Lite: plik o innej nazwie"
cmp "$FX/ren-out/MojaGra/romfs/bin/appli/x.arc" "$M/romfs/bin/appli/x.arc" || fail "Lite: wynik pliku o innej nazwie (suma SHA-256)"
echo "  ok  - plik o innej nazwie dopasowany po sumie SHA-256"

if [ -z "${APPLY_ONLY:-}" ]; then
(cd "$T" && $RUN --build-solo "$M" "$T/solo/lite.xdp" exe | tail -1 | grep -q "BUILT-SOLO delta=0 added=4 standalone=True") || fail "Lite: budowa bez oryginalu"
node -e "
const core=require('$ROOT/electron/core/index.cjs');
const ctx=()=>core.createContext({onLog(){},onProgress(){}});
(async()=>{
 const i=await core.apply.inspect('$T/solo/lite.xdp');
 if(i.requiresOriginal!==false||!i.standalone||i.deltaCount!==0) throw new Error('inspect: '+JSON.stringify([i.requiresOriginal,i.standalone,i.deltaCount]));
 const v=await core.apply.verifyPatch({patchFile:'$T/solo/lite.exe'},ctx()); if(!v.ok||!v.embedded) throw new Error('verify exe');
 const r=await core.apply.run({patchFile:'$T/solo/lite.xdp',rootDir:'',outDir:'$T/solo/out2',mode:'folder'},ctx());
 if(!r.ok) throw new Error('apply Node');
})().catch(e=>{console.error(e);process.exit(1)});" || fail "Node nie czyta patcha bez oryginalu zbudowanego przez Lite"
for f in romfs/bin/appli/x.arc romfs/bin/same.bin exefs/main.npdm; do cmp "$T/solo/out2/MojaGra/$f" "$M/$f" || fail "solo Lite->Node: $f"; done
echo "  ok  - Lite -> Node: patch bez oryginalu (deflate), wynik zgodny"
fi
if [ -z "${APPLY_ONLY:-}" ]; then
echo "> 3. rodzaj patcha: budowa w Lite (tylko .xdp) -> weryfikacja i stosowanie w Node"
rm -rf "$T/ll"; mkdir -p "$T/ll"
(cd "$T" && $RUN --build-locked "$FX/mod/MojaGra" "$FX/orig" "$T/ll/lite.xdp" | tail -1 | grep -q "BUILT-LOCKED locked=True") || fail "Lite: budowa patcha (3. rodzaj)"
node -e "
const core=require('$ROOT/electron/core/index.cjs');
const fs=require('fs');
const ctx=()=>core.createContext({onLog(){},onProgress(){}});
(async()=>{
 if(fs.existsSync('$T/ll/lite.exe')) throw new Error('Lite nie moze tworzyc .exe w 3. rodzaju');
 const ins=await core.apply.inspect('$T/ll/lite.xdp');
 const lk=ins.original;
 if(!ins.lockInManifest||lk.method!=='sha256'||lk.rootType!=='folder'||!lk.fileCount) throw new Error('opis: '+JSON.stringify(ins));
 const ok=await core.apply.analyze({patchFile:'$T/ll/lite.xdp',rootDir:'$FX/orig'},ctx());
 if(!ok.originalCheck||!ok.originalCheck.ok) throw new Error('Node: dobry oryginal odrzucony: '+JSON.stringify(ok.originalCheck));
 const bad=await core.apply.analyze({patchFile:'$T/ll/lite.xdp',rootDir:'$FX/lk-bad'},ctx());
 if(bad.originalCheck.ok) throw new Error('Node: zly oryginal przyjety');
 const r=await core.apply.run({patchFile:'$T/ll/lite.xdp',rootDir:'$FX/orig',outDir:'$T/ll/out',mode:'folder'},ctx());
 if(!r.ok||!r.originalCheck.ok) throw new Error('Node: apply');
})().catch(e=>{console.error(e);process.exit(1)});" || fail "Node nie weryfikuje/stosuje pliku wykonawczego zbudowanego przez Lite"
for f in romfs/bin/appli/x.arc romfs/bin/same.bin exefs/main.npdm; do cmp "$T/ll/out/MojaGra/$f" "$M/$f" || fail "Node (plik wykonawczy z Lite): $f"; done
rm -rf "$T/ll/out2"; (cd "$T" && $RUN "$T/ll/lite.xdp" "$FX/orig" "$T/ll/out2" folder | tail -1 | grep -q "failed=0 ") || fail "Lite stosuje wlasny plik wykonawczy"
(cd "$T" && $RUN "$T/ll/lite.xdp" "$FX/lk-bad" "$T/ll/out3" folder || true) | grep -q "ERROR Wskazany oryginał nie jest zgodny" || fail "Lite: wlasny plik wykonawczy – zly oryginal"
echo "  ok  - Lite buduje .xdp z opisem oryginalu; Node i Lite weryfikuja zgodny oryginal i odrzucaja zly"
(cd "$T" && $RUN --build-locked "$FX/mod/MojaGra" "$FX/orig" "$T/ll/size.xdp" size | tail -1 | grep -q "method=size") || fail "Lite: metoda size"
echo "  ok  - Lite: metoda „rozmiar”"
fi
if [ -z "${APPLY_ONLY:-}" ]; then
echo "> kompresja patcha w Lite (1.11.0): poziom 0 vs 9, kompresja wtorna (z awaryjnym powrotem), pelne kopie deflate"
rm -rf "$T/cp"; mkdir -p "$T/cp/mod" "$T/cp/orig"
head -c 200000 /dev/urandom > "$T/cp/orig/a.bin"
node -e "const fs=require('fs');const b=fs.readFileSync('$T/cp/orig/a.bin');const m=Buffer.from(b);m.fill(7,1000,3000);fs.writeFileSync('$T/cp/mod/a.bin',m);fs.writeFileSync('$T/cp/mod/tekst.txt',Buffer.from('powtarzalny tekst 1234567890\\n'.repeat(8000)));"
(cd "$T" && $RUN --build-comp "$T/cp/mod" "$T/cp/orig" "$T/cp/l0.xdp" 0 default | tail -1 | grep -q "BUILT-COMP") || fail "Lite: poziom 0"
(cd "$T" && $RUN --build-comp "$T/cp/mod" "$T/cp/orig" "$T/cp/l9.xdp" 9 default | tail -1 | grep -q "BUILT-COMP") || fail "Lite: poziom 9"
S0=$(stat -c %s "$T/cp/l0.xdp"); S9=$(stat -c %s "$T/cp/l9.xdp")
[ "$S9" -lt "$((S0 / 3))" ] || fail "Lite: kompresja powinna zmniejszyc patch (poziom 0: $S0 B, poziom 9: $S9 B)"
echo "  ok  - nowy plik tekstowy skompresowany deflate: $S0 B -> $S9 B"
LZ="$(cd "$T" && $RUN --build-comp "$T/cp/mod" "$T/cp/orig" "$T/cp/lz.xdp" 9 lzma)"
echo "$LZ" | tail -1 | grep -q "BUILT-COMP" || fail "Lite: -S lzma powinno zakonczyc sie patchem (z awaryjnym powrotem): $LZ"
echo "  ok  - kompresja wtorna LZMA: patch powstaje (jesli xdelta3 nie zna LZMA, Lite liczy delte ponownie z ustawieniem domyslnym)"
(cd "$T" && $RUN --build-comp "$T/cp/mod" "$T/cp/orig" "$T/cp/dj.xdp" 6 djw | tail -1 | grep -q "BUILT-COMP") || fail "Lite: -S djw"
node -e "
const core=require('$ROOT/electron/core/index.cjs');
const fs=require('fs');const crypto=require('crypto');
const ctx=()=>core.createContext({onLog(){},onProgress(){}});
const sha=p=>crypto.createHash('sha256').update(fs.readFileSync(p)).digest('hex');
(async()=>{
 for (const n of ['l0','l9','lz','dj']) {
  const o='$T/cp/out-'+n;
  const r=await core.apply.run({patchFile:'$T/cp/'+n+'.xdp',rootDir:'$T/cp/orig',outDir:o,mode:'folder'},ctx());
  if(!r.ok) throw new Error('apply '+n);
  const base=fs.existsSync(o+'/mod')?o+'/mod':o+'/'+fs.readdirSync(o)[0];
  for (const f of ['a.bin','tekst.txt']) if(sha(base+'/'+f)!==sha('$T/cp/mod/'+f)) throw new Error(n+': '+f);
 }
 const i=await core.apply.inspect('$T/cp/l9.xdp');
 if(i.options && i.options.level!==undefined && i.options.level!==9) throw new Error('level w manifescie: '+JSON.stringify(i.options));
})().catch(e=>{console.error(e);process.exit(1)});" || fail "Node nie stosuje patchy z kompresja z Lite"
rm -rf "$T/cp/out-solo"; (cd "$T" && $RUN --build-comp "$T/cp/mod" "$T/cp/orig" "$T/cp/solo9.xdp" 9 default solo | tail -1 | grep -q "BUILT-COMP") || fail "Lite: solo poziom 9"
(cd "$T" && $RUN --build-comp "$T/cp/mod" "$T/cp/orig" "$T/cp/solo0.xdp" 0 default solo | tail -1 | grep -q "BUILT-COMP") || fail "Lite: solo poziom 0"
[ "$(stat -c %s "$T/cp/solo9.xdp")" -lt "$(( $(stat -c %s "$T/cp/solo0.xdp") * 9 / 10 ))" ] || fail "Lite: poziom 0 w trybie bez oryginalu powinien byc wiekszy niz 9"
echo "  ok  - Lite: patche z kompresja (poziomy 0/9, LZMA, DJW, bez oryginalu) stosowane w Node bajt-w-bajt"
echo "> budowa patcha silnikiem Lite -> stosowanie w Node (foldery)"
rm -rf "$T/lb"; mkdir -p "$T/lb"
(cd "$T" && $RUN --build "$FX/mod/MojaGra" "$FX/orig" "$T/lb/lite.xdp" exe identical | tail -1 | grep -q "BUILT delta=") || fail "budowa Lite"
node -e "
const core=require('$ROOT/electron/core/index.cjs');
const ctx=()=>core.createContext({onLog(){},onProgress(){}});
(async()=>{
 const i=await core.apply.inspect('$T/lb/lite.xdp');
 if(i.version!==4||i.checksums.join()!=='crc32,md5,sha1,sha256'||!i.entryHashes) throw new Error('manifest Lite: '+JSON.stringify([i.version,i.checksums,i.entryHashes]));
 const v=await core.apply.verifyPatch({patchFile:'$T/lb/lite.xdp'},ctx());
 if(!v.ok) throw new Error('Node verifyPatch na patchu z Lite: '+JSON.stringify(v));
 const ve=await core.apply.verifyPatch({patchFile:'$T/lb/lite.exe'},ctx());
 if(!ve.ok||!ve.embedded) throw new Error('verify .exe z Lite');
 const r=await core.apply.run({patchFile:'$T/lb/lite.xdp',rootDir:'$FX/orig',outDir:'$T/lb/out',mode:'folder'},ctx());
 if(!r.ok||!r.verifiedWritten) throw new Error('apply Node na patchu z Lite');
})().catch(e=>{console.error(e);process.exit(1)});" || fail "Node nie czyta patcha zbudowanego przez Lite"
for f in romfs/bin/appli/x.arc romfs/bin/same.bin exefs/main.npdm; do
  cmp "$T/lb/out/mod/$f" "$M/$f" 2>/dev/null || cmp "$T/lb/out/MojaGra/$f" "$M/$f" || fail "Node apply (patch z Lite): $f"
done
[ -f "$T/lb/lite.sha256" ] || fail "brak pliku .sha256"
grep -q "$(sha256sum "$T/lb/lite.xdp" | cut -d' ' -f1)" "$T/lb/lite.sha256" || fail "suma w .sha256"
echo "  ok  - patch z Lite: manifest v4, verifyPatch Node OK, apply Node OK, plik .sha256"
echo "> ten sam patch z Lite stosowany przez Lite"
rm -rf "$T/lb/out2"; (cd "$T" && $RUN "$T/lb/lite.xdp" "$FX/orig" "$T/lb/out2" folder | tail -1 | grep -q "failed=0 ") || fail "apply Lite patch Lite"
echo "  ok  - Lite -> Lite"
echo "> para plikow .txt -> .jpg (Lite buduje, Node stosuje)"
mkdir -p "$T/pr/o" "$T/pr/m" "$T/pr/root"; printf '1' > "$T/pr/o/1.txt"; printf '1' > "$T/pr/root/1.txt"
head -c 30000 /dev/urandom > "$T/pr/m/1.jpg"
(cd "$T" && $RUN --build "$T/pr/m/1.jpg" "$T/pr/o/1.txt" "$T/pr/para.xdp" exe | tail -1 | grep -q "pair=True") || fail "para plikow Lite"
node -e "
const core=require('$ROOT/electron/core/index.cjs');
const ctx=()=>core.createContext({onLog(){},onProgress(){}});
core.apply.run({patchFile:'$T/pr/para.exe',rootDir:'$T/pr/root',outDir:'$T/pr/wynik',mode:'folder'},ctx()).then(r=>{if(!r.ok)process.exit(1)},()=>process.exit(1));" || fail "Node apply pary z .exe z Lite"
cmp "$T/pr/wynik/1.jpg" "$T/pr/m/1.jpg" || fail "wynik pary"
echo "  ok  - 1.txt -> 1.jpg: patch i samodzielny .exe z Lite dzialaja w Node"
fi
echo "WSZYSTKIE TESTY LITE OK"
