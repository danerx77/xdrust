# Budowanie wersji LITE programu (WinForms, jeden plik lite\XdpLite.cs) - NIE wymaga Node.js ani npm.
# Potrzebny jest tylko Windows (csc.exe z .NET Framework 4.x) i internet przy pierwszym uruchomieniu (pobranie xdelta3.exe).
# Uruchamiane przez build.bat / build-lite.bat:
#
#   -Variant lite   LITE        : stosowanie + BUDOWANIE patchy            -> release\XDelta-Patcher-Lite-<wersja>.exe (+ bin\XdpLite.exe)
#   -Variant mini   LITE MINI   : tylko STOSOWANIE patchy (APPLY_ONLY)     -> release\XDelta-Patcher-Mini-<wersja>.exe (+ bin\XdpApply.exe)
#   -Variant both   obie wersje Lite (domyslnie)
#   -Variant stub   tylko wzorzec samodzielnych patcherow: Mini -> bin\XdpApply.exe (bez pliku w release\) - uzywa go pelna wersja
#
# UWAGA (dla edytujacych): plik ma byc ASCII (PowerShell 5.1 czyta pliki bez BOM jako ANSI),
# a do csc.exe przekazujemy SCIEZKI WZGLEDNE bez spacji - dzieki temu nie ma problemow z cudzyslowami
# (przyczyna bledu CS1566: /resource:"plik,nazwa" w cudzyslowie jest czytany jako jedna sciezka).

param(
    [ValidateSet('lite', 'mini', 'both', 'stub')]
    [string]$Variant = 'both'
)

$ErrorActionPreference = 'Stop'
$XdeltaVersion = '3.3.0'
$XdeltaUrl = "https://github.com/jmacd/xdelta/releases/download/v$XdeltaVersion/xdelta3-$XdeltaVersion-windows-x86_64.zip"

function Fail([string]$msg) {
    Write-Host ''
    Write-Host "[BLAD] $msg" -ForegroundColor Red
    exit 1
}

# ikona EXE: lite\icon.ico (w repozytorium). Gdy jej brak, a jest build\icon.png - generujemy ja (PNG w ICO: 256/48/32/24/16) przez System.Drawing
function Ensure-Icon {
    if (Test-Path 'lite\icon.ico') { return }
    if (-not (Test-Path 'build\icon.png')) { Write-Host '[Lite] UWAGA: brak lite\icon.ico i build\icon.png - EXE bedzie bez ikony.' -ForegroundColor Yellow; return }
    try {
        Add-Type -AssemblyName System.Drawing
        $src = [System.Drawing.Image]::FromFile((Resolve-Path 'build\icon.png').Path)
        $sizes = @(256, 48, 32, 24, 16)
        $frames = @()
        foreach ($sz in $sizes) {
            $bmp = New-Object System.Drawing.Bitmap $sz, $sz, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
            $g = [System.Drawing.Graphics]::FromImage($bmp)
            $g.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
            $g.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::HighQuality
            $g.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
            $g.DrawImage($src, 0, 0, $sz, $sz)
            $g.Dispose()
            $ms = New-Object System.IO.MemoryStream
            $bmp.Save($ms, [System.Drawing.Imaging.ImageFormat]::Png)
            $bmp.Dispose()
            $frames += , $ms.ToArray()
            $ms.Dispose()
        }
        $src.Dispose()
        $out = New-Object System.IO.MemoryStream
        $bw = New-Object System.IO.BinaryWriter $out
        $bw.Write([UInt16]0); $bw.Write([UInt16]1); $bw.Write([UInt16]$sizes.Count)
        $offset = 6 + 16 * $sizes.Count
        for ($i = 0; $i -lt $sizes.Count; $i++) {
            $sz = $sizes[$i]
            $dim = 0
            if ($sz -lt 256) { $dim = $sz }
            $bw.Write([Byte]$dim); $bw.Write([Byte]$dim); $bw.Write([Byte]0); $bw.Write([Byte]0)
            $bw.Write([UInt16]1); $bw.Write([UInt16]32)
            $bw.Write([UInt32]$frames[$i].Length); $bw.Write([UInt32]$offset)
            $offset += $frames[$i].Length
        }
        foreach ($f in $frames) { $bw.Write($f) }
        $bw.Flush()
        [System.IO.File]::WriteAllBytes((Join-Path (Get-Location).Path 'lite\icon.ico'), $out.ToArray())
        Write-Host '[Lite] Wygenerowano lite\icon.ico z build\icon.png'
    } catch {
        Write-Host ('[Lite] UWAGA: nie udalo sie wygenerowac ikony: ' + $_.Exception.Message) -ForegroundColor Yellow
    }
}

# kompilacja jednego wariantu: $name = lite | mini ; $toRelease = czy zapisac plik w release\
function Build-One([string]$name, [bool]$toRelease, [string]$csc, [string]$ver) {
    $isMini = ($name -eq 'mini')
    $title = 'XDelta Patcher Lite'
    $label = 'LITE (stosowanie + budowanie)'
    $stubName = 'bin\XdpLite.exe'
    $out = "release\XDelta-Patcher-Lite-$ver.exe"
    if ($isMini) {
        $title = 'XDelta Patcher Mini'
        $label = 'LITE MINI (tylko stosowanie)'
        $stubName = 'bin\XdpApply.exe'
        $out = "release\XDelta-Patcher-Mini-$ver.exe"
    }
    if (-not $toRelease) { $out = "lite\obj\XdpStub-$name.exe" }

    $asm = "lite\obj\AssemblyInfo.$name.g.cs"
    $asmText = @(
        'using System.Reflection;',
        "[assembly: AssemblyTitle(""$title"")]",
        "[assembly: AssemblyVersion(""$ver.0"")]",
        "[assembly: AssemblyFileVersion(""$ver.0"")]"
    )
    Set-Content -Path $asm -Value $asmText -Encoding ASCII

    $log = "lite\obj\csc-$name.log"
    if (Test-Path $out) { Remove-Item -Force $out }

    $cscArgs = @(
        '/nologo', '/target:winexe', '/optimize+', '/platform:anycpu', '/codepage:65001',
        "/out:$out",
        '/resource:bin\xdelta3.exe,xdelta3.exe',
        '/r:System.dll', '/r:System.Core.dll', '/r:System.Drawing.dll', '/r:System.Windows.Forms.dll',
        '/r:System.Web.Extensions.dll', '/r:System.IO.Compression.dll', '/r:System.IO.Compression.FileSystem.dll'
    )
    if ($isMini) { $cscArgs += '/define:APPLY_ONLY' }
    if (Test-Path 'lite\icon.ico') { $cscArgs += '/win32icon:lite\icon.ico' }
    $cscArgs += 'lite\XdpLite.cs'
    $cscArgs += $asm

    Write-Host "[Lite] Kompilacja: $label ..."
    $prev = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    $output = & $csc @cscArgs 2>&1 | ForEach-Object { $_.ToString() }
    $code = $LASTEXITCODE
    $ErrorActionPreference = $prev
    $output | Set-Content -Path $log -Encoding UTF8

    if (($code -ne 0) -or (-not (Test-Path $out))) {
        Write-Host ''
        Write-Host "[BLAD] Kompilacja wersji $label nie powiodla sie. Komunikaty kompilatora:" -ForegroundColor Red
        Write-Host '------------------------------------------------------------'
        $output | ForEach-Object { Write-Host $_ }
        Write-Host '------------------------------------------------------------'
        Write-Host "Pelny log zapisano w: $log"
        exit 1
    }
    # kopie jako wzorce samodzielnych patcherow (.exe z wbudowanym patchem) - uzywa ich pelna wersja (Buduj patch)
    try { Copy-Item -Force $out $stubName } catch { Write-Host ('[Lite] Nie skopiowano do ' + $stubName + ': ' + $_.Exception.Message) -ForegroundColor Yellow }
    $size = (Get-Item $out).Length
    Write-Host ("[Lite] OK: $out  -  " + [int]($size / 1024) + ' KB') -ForegroundColor Green
}

try {
    $root = Split-Path -Parent $PSScriptRoot
    Set-Location -LiteralPath $root
    [Environment]::CurrentDirectory = $root

    # --- wersja programu z package.json (bez Node.js) ---
    $ver = '1.0.0'
    if (Test-Path 'package.json') {
        try {
            $pj = Get-Content -Raw -Encoding UTF8 'package.json' | ConvertFrom-Json
            if ($pj.version -match '^\d+\.\d+\.\d+') { $ver = $Matches[0] }
        } catch { }
    }
    Write-Host "[Lite] Wersja programu: $ver   wariant: $Variant"

    if (-not (Test-Path 'lite\XdpLite.cs')) { Fail 'Brak pliku lite\XdpLite.cs' }

    # --- xdelta3.exe ---
    $exe = 'bin\xdelta3.exe'
    $marker = 'bin\xdelta3.version'
    $have = ''
    if (Test-Path $marker) {
        $txt = Get-Content -Raw $marker
        if ($txt) { $have = $txt.Trim() }
    }
    $haveExe = (Test-Path $exe) -and ((Get-Item $exe).Length -gt 100000)
    if ($haveExe -and $have -eq $XdeltaVersion) {
        Write-Host "[xdelta] bin\xdelta3.exe ($XdeltaVersion) juz istnieje - pomijam pobieranie."
    } else {
        Write-Host "[xdelta] Pobieranie xdelta3 $XdeltaVersion (Windows x86_64) ..."
        try {
            [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
            New-Item -ItemType Directory -Force -Path 'bin' | Out-Null
            $zip = Join-Path ([IO.Path]::GetTempPath()) ('xdelta3-' + [Guid]::NewGuid().ToString('N') + '.zip')
            (New-Object Net.WebClient).DownloadFile($XdeltaUrl, $zip)
            Add-Type -AssemblyName System.IO.Compression.FileSystem
            $za = [IO.Compression.ZipFile]::OpenRead($zip)
            try {
                $entry = $za.Entries | Where-Object { $_.FullName -match '(^|/)xdelta3\.exe$' } | Select-Object -First 1
                if (-not $entry) { throw 'W archiwum nie znaleziono xdelta3.exe' }
                [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, (Join-Path $root $exe), $true)
            } finally { $za.Dispose() }
            Remove-Item -Force $zip -ErrorAction SilentlyContinue
            if ((Get-Item $exe).Length -lt 100000) { throw 'Pobrany plik jest za maly' }
            Set-Content -Path $marker -Value $XdeltaVersion -Encoding ASCII
            Write-Host ('[xdelta] Zapisano bin\xdelta3.exe (' + [int]((Get-Item $exe).Length / 1024) + ' KB)')
        } catch {
            if ($haveExe) {
                Write-Host ('[xdelta] Nie udalo sie pobrac (' + $_.Exception.Message + ') - uzywam istniejacego bin\xdelta3.exe') -ForegroundColor Yellow
            } else {
                Fail ('Nie udalo sie pobrac xdelta3.exe: ' + $_.Exception.Message + "`n       Pobierz recznie: $XdeltaUrl`n       i zapisz xdelta3.exe jako bin\xdelta3.exe")
            }
        }
    }

    # --- kompilator csc.exe (czesc Windowsa) ---
    $csc = $null
    foreach ($c in @("$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe", "$env:WINDIR\Microsoft.NET\Framework\v4.0.30319\csc.exe")) {
        if (Test-Path $c) { $csc = $c; break }
    }
    if (-not $csc) { Fail 'Nie znaleziono csc.exe (kompilator .NET Framework 4.x). Powinien byc w %WINDIR%\Microsoft.NET\Framework64\v4.0.30319\' }
    Write-Host "[Lite] Kompilator: $csc"

    New-Item -ItemType Directory -Force -Path 'lite\obj', 'release', 'bin' | Out-Null
    Ensure-Icon

    switch ($Variant) {
        'lite' { Build-One 'lite' $true $csc $ver }
        'mini' { Build-One 'mini' $true $csc $ver }
        'both' { Build-One 'mini' $true $csc $ver; Build-One 'lite' $true $csc $ver }
        'stub' { Build-One 'mini' $false $csc $ver }
    }
    exit 0
} catch {
    Fail ('Nieoczekiwany blad: ' + $_.Exception.Message)
}
