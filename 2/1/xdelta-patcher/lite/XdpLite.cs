// XDelta Patcher Lite – minimalistyczny program (WinForms, .NET Framework 4.x). Jeden plik źródłowy, DWA warianty (symbol kompilacji):
//   (domyślnie)   Lite „budowa + stosowanie”  – stosuje patche .xdp ORAZ buduje je (foldery i pary plików), samodzielne .exe, sumy kontrolne,
//   /define:APPLY_ONLY  Lite „tylko stosowanie” – najmniejszy program: stosuje patche .xdp / samodzielne .exe, sprawdza integralność i sumy.
// Kompilowany zwykłym csc.exe z Windowsa (build-lite.bat; Node.js NIE jest potrzebny). xdelta3.exe jest wbudowany jako zasób.
// Logika (format .xdp v1–v4, dopasowanie po strukturze folderów, sumy CRC-32/MD5/SHA-1/SHA-256) jest zgodna z electron/core/*.cjs.
// Samodzielny .exe NIE wypakowuje patcha do %TEMP% – patch jest czytany bezpośrednio z własnego pliku (okno w .exe).
// UWAGA: kod pisany w C# 5 (kompilator z .NET Framework) – bez interpolacji $"", operatora ?. itp.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.IO;
using System.IO.Compression;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using Microsoft.Win32;
using System.Web.Script.Serialization;
using System.Windows.Forms;

namespace XdpLite
{
    // ───────────────────────────── model patcha ─────────────────────────────

    class PatchEntry
    {
        public string Path = "";
        public string OutPath = "";   // (v3) ścieżka w folderze zmodyfikowanym, np. romfs/bin/x.arc
        public string Type = "delta"; // delta | add
        public bool Identical;
        public string Entry = "";
        public long SourceSize;
        public string SourceSha = "";
        public long TargetSize;
        public string TargetSha = "";
        public long PatchSize;
        public string EntrySha = "";  // (v4) SHA-256 samej delty – kontrola integralności patcha bez oryginałów
        public Dictionary<string, string> SourceHashes = new Dictionary<string, string>(); // (v4) dodatkowe sumy: crc32, md5, sha1…
        public Dictionary<string, string> TargetHashes = new Dictionary<string, string>();
    }

    class PatchManifest
    {
        public string Name = "";
        public string Description = "";
        public int Version = 1;
        public string RootFolder = "";
        public bool HasLayout;        // (v3) patch zawiera strukturę folderu zmodyfikowanego
        public string LayoutTop = ""; // foldery najwyższego poziomu tej struktury, np. "exefs, romfs"
        public string Xdelta = "";
        public string CreatedWith = "";
        public bool Pair;             // (v4) patch pary plików (dwa pojedyncze pliki)
        public bool Standalone;       // (1.6.0) patch zbudowany z samych zmodyfikowanych plików (bez oryginału)
        public OriginalLock Lock;     // (v5, 1.10.0) opis oryginału wymaganego do uruchomienia patcha („oryginał inny + zmodyfikowane pliki”)
        public bool EntryHashes;      // (v4) patch zawiera sumy wpisów – można sprawdzić integralność
        public List<string> Algos = new List<string>(new string[] { "sha256" }); // algorytmy sum zapisane w patchu
        public int SrcWindowMB = 64;
        public List<PatchEntry> Files = new List<PatchEntry>();
    }

    /// <summary>(1.10.0) Jeden plik oryginału zapisany w pliku wykonawczym: ścieżka względna, rozmiar, SHA-256.</summary>
    class LockFile
    {
        public string Path = "";
        public long Size;
        public string Sha256 = "";
    }

    /// <summary>(1.10.0) Opis oryginału zapisany w patchu (manifest.lock, format v5; dawniej w pliku .exe – stopka XDPEXE03) – porównywany z oryginałem wskazanym przy stosowaniu.</summary>
    class OriginalLock
    {
        public string Method = "sha256"; // "sha256" (suma kontrolna) albo "size" (sam rozmiar)
        public string RootType = "folder";
        public string RootName = "";
        public List<LockFile> Files = new List<LockFile>();
    }

    /// <summary>(1.10.0) Wynik porównania oryginału z opisem.</summary>
    class OriginalCheck
    {
        public bool Ok;
        public string Message = "";
        public string Kind = "lock";  // lock = porównanie z opisem oryginału z patcha · delta = sumy SHA-256 plików względem delt · none = oryginał niepotrzebny
        public string State = "";     // ok | bad | already | none | none-matched
        public int Total, Checked, Verified, ProblemCount, Already, Wrong, Missing;
    }

    class FileRec
    {
        public string Rel;
        public string Abs;
        public long Size;
        public string[] Parts;
        public string[] LParts;
    }

    class PlanRow
    {
        public PatchEntry E;
        public string Status; // exact | suffix | ambiguous | missing | add
        public FileRec Root;
        public string OutRel;   // ścieżka wg folderu głównego (oryginału)
        public string FinalRel; // ścieżka faktycznego zapisu (struktura z patcha albo OutRel)
    }

    class CancelException : Exception
    {
        public CancelException() : base("Operacja została anulowana") { }
    }

    class ApplyOptions
    {
        public string PatchFile;
        public string RootDir;
        public bool InPlace;
        public string OutDir;
        public bool Backup;
        public bool Force;
        public bool UseRootFolder;
        public bool UseLayout;
        public bool VerifyWritten = true; // po zapisie wczytaj plik z dysku i porównaj wszystkie sumy z patcha
    }

    class ApplyCounts
    {
        public int Patched, Added, Already, Missing, Mismatch, Failed, Verified;
    }

    /// <summary>CRC-32 (ta sama definicja co zlib / ZIP / SFV).</summary>
    static class Crc32
    {
        static readonly uint[] table = Build();
        static uint[] Build()
        {
            uint[] t = new uint[256];
            for (uint n = 0; n < 256; n++)
            {
                uint c = n;
                for (int k = 0; k < 8; k++) c = (c & 1) != 0 ? 0xEDB88320u ^ (c >> 1) : c >> 1;
                t[n] = c;
            }
            return t;
        }
        public static uint Update(uint prev, byte[] b, int off, int n)
        {
            uint c = ~prev;
            for (int i = off; i < off + n; i++) c = table[(c ^ b[i]) & 0xFF] ^ (c >> 8);
            return ~c;
        }
    }

    /// <summary>Liczy kilka sum naraz w jednym przebiegu: crc32, md5, sha1, sha256, sha512.</summary>
    class MultiHasher
    {
        public static readonly string[] All = new string[] { "crc32", "md5", "sha1", "sha256", "sha512" };
        public static readonly string[] Labels = new string[] { "CRC-32", "MD5", "SHA-1", "SHA-256", "SHA-512" };
        readonly List<string> algos = new List<string>();
        uint crc;
        HashAlgorithm md5, sha1, sha256, sha512;

        public MultiHasher(IEnumerable<string> want)
        {
            List<string> w = new List<string>();
            if (want != null) foreach (string a in want) w.Add((a ?? "").ToLowerInvariant());
            foreach (string a in All) if (w.Contains(a)) algos.Add(a);
            if (algos.Count == 0) algos.Add("sha256");
            if (algos.Contains("md5")) md5 = MD5.Create();
            if (algos.Contains("sha1")) sha1 = SHA1.Create();
            if (algos.Contains("sha256")) sha256 = SHA256.Create();
            if (algos.Contains("sha512")) sha512 = SHA512.Create();
        }

        public void Update(byte[] b, int off, int n)
        {
            if (algos.Contains("crc32")) crc = Crc32.Update(crc, b, off, n);
            if (md5 != null) md5.TransformBlock(b, off, n, null, 0);
            if (sha1 != null) sha1.TransformBlock(b, off, n, null, 0);
            if (sha256 != null) sha256.TransformBlock(b, off, n, null, 0);
            if (sha512 != null) sha512.TransformBlock(b, off, n, null, 0);
        }

        static string Hex(byte[] b) { return BitConverter.ToString(b).Replace("-", "").ToLowerInvariant(); }

        public Dictionary<string, string> Final()
        {
            Dictionary<string, string> r = new Dictionary<string, string>();
            byte[] none = new byte[0];
            foreach (string a in algos)
            {
                if (a == "crc32") r[a] = crc.ToString("x8");
                else
                {
                    HashAlgorithm h = a == "md5" ? md5 : a == "sha1" ? sha1 : a == "sha256" ? sha256 : sha512;
                    h.TransformFinalBlock(none, 0, 0);
                    r[a] = Hex(h.Hash);
                    h.Dispose();
                }
            }
            return r;
        }

        /// <summary>Zgaduje algorytm po długości sumy szesnastkowej (8/32/40/64/128 znaków).</summary>
        public static string Detect(string hex)
        {
            string h = Normalize(hex);
            if (h.Length == 0) return null;
            foreach (char c in h) if (!Uri.IsHexDigit(c)) return null;
            switch (h.Length)
            {
                case 8: return "crc32";
                case 32: return "md5";
                case 40: return "sha1";
                case 64: return "sha256";
                case 128: return "sha512";
            }
            return null;
        }

        public static string Normalize(string s)
        {
            string t = (s ?? "").Trim();
            if (t.StartsWith("0x", StringComparison.OrdinalIgnoreCase)) t = t.Substring(2);
            return t.Replace(" ", "").Replace(":", "").Replace("-", "").ToLowerInvariant();
        }

        public static string Label(string algo)
        {
            int i = Array.IndexOf(All, algo);
            return i >= 0 ? Labels[i] : algo;
        }

        /// <summary>Zwraca listę algorytmów, których suma w „actual” nie zgadza się z „want” (puste = wszystko zgodne).</summary>
        public static List<string> Diff(Dictionary<string, string> want, Dictionary<string, string> actual)
        {
            List<string> bad = new List<string>();
            foreach (string a in All)
            {
                string w, h;
                if (want.TryGetValue(a, out w) && !string.IsNullOrEmpty(w) && actual.TryGetValue(a, out h) && !string.Equals(w, h, StringComparison.OrdinalIgnoreCase)) bad.Add(a);
            }
            return bad;
        }
    }

    /// <summary>Fragment pliku [start, start+len) jako strumień do odczytu – tak czytamy patch wbudowany w .exe (bez wypakowywania do %TEMP%).</summary>
    class WindowStream : Stream
    {
        readonly Stream inner;
        readonly long start, len;
        long pos;
        public WindowStream(Stream inner, long start, long len) { this.inner = inner; this.start = start; this.len = len; }
        public override bool CanRead { get { return true; } }
        public override bool CanSeek { get { return true; } }
        public override bool CanWrite { get { return false; } }
        public override long Length { get { return len; } }
        public override long Position { get { return pos; } set { Seek(value, SeekOrigin.Begin); } }
        public override void Flush() { }
        public override int Read(byte[] buffer, int offset, int count)
        {
            long left = len - pos;
            if (left <= 0) return 0;
            inner.Position = start + pos;
            int n = inner.Read(buffer, offset, (int)Math.Min((long)count, left));
            pos += n;
            return n;
        }
        public override long Seek(long offset, SeekOrigin origin)
        {
            long np = origin == SeekOrigin.Begin ? offset : origin == SeekOrigin.Current ? pos + offset : len + offset;
            if (np < 0) throw new IOException("Przesunięcie przed początkiem okna.");
            pos = np;
            return pos;
        }
        public override void SetLength(long value) { throw new NotSupportedException(); }
        public override void Write(byte[] buffer, int offset, int count) { throw new NotSupportedException(); }
        protected override void Dispose(bool disposing)
        {
            if (disposing) inner.Dispose();
            base.Dispose(disposing);
        }
    }

    // ───────────────────────────── silnik ─────────────────────────────

    class Engine
    {
        public volatile bool Cancelled;
        public Action<string, string> Log = delegate { };       // poziom, tekst
        public Action<double, string> Progress = delegate { };  // 0..1, opis
        Process child;
        long lastTick;
        string rootFileAbs; // (1.9.0) oryginał wskazany jako POJEDYNCZY PLIK – pełna ścieżka (null = oryginałem jest folder)
        string skipDir; // folder wyjściowy leżący wewnątrz folderu głównego – nie skanujemy go (inaczej wynik poprzedniego uruchomienia dublowałby pliki)

        const string AppTitle = "XDelta Patcher Lite";

        // ---------- narzędzia ----------

        public void Cancel()
        {
            Cancelled = true;
            Process p = child;
            if (p != null)
            {
                try { p.Kill(); } catch { }
            }
        }

        void Check()
        {
            if (Cancelled) throw new CancelException();
        }

        void Report(double v, string label, bool force)
        {
            long now = Environment.TickCount;
            if (!force && now - lastTick < 80) return;
            lastTick = now;
            Progress(Math.Max(0, Math.Min(1, v)), label);
        }

        static string Hex(byte[] b)
        {
            return BitConverter.ToString(b).Replace("-", "").ToLowerInvariant();
        }

        static bool IsAscii(string s)
        {
            foreach (char c in s) if (c < 0x20 || c > 0x7e) return false;
            return true;
        }

        /// <summary>Liczy wskazane sumy pliku w jednym przebiegu (crc32, md5, sha1, sha256, sha512).</summary>
        public Dictionary<string, string> HashFileMulti(string file, IEnumerable<string> algos, Action<long> onBytes)
        {
            MultiHasher h = new MultiHasher(algos);
            using (FileStream fs = new FileStream(file, FileMode.Open, FileAccess.Read, FileShare.ReadWrite, 1 << 20))
            {
                byte[] buf = new byte[1 << 20];
                int n;
                while ((n = fs.Read(buf, 0, buf.Length)) > 0)
                {
                    Check();
                    h.Update(buf, 0, n);
                    if (onBytes != null) onBytes(n);
                }
            }
            return h.Final();
        }

        /// <summary>Statyczne SHA-256 pliku (bez anulowania i postępu) – dla metod statycznych.</summary>
        public static string Sha256OfFile(string file)
        {
            MultiHasher h = new MultiHasher(new string[] { "sha256" });
            using (FileStream fs = new FileStream(file, FileMode.Open, FileAccess.Read, FileShare.ReadWrite, 1 << 20))
            {
                byte[] buf = new byte[1 << 20];
                int n;
                while ((n = fs.Read(buf, 0, buf.Length)) > 0) h.Update(buf, 0, n);
            }
            return h.Final()["sha256"];
        }

        string HashFile(string file, Action<long> onBytes)
        {
            return HashFileMulti(file, new string[] { "sha256" }, onBytes)["sha256"];
        }

        /// <summary>Algorytmy do policzenia dla wpisu: SHA-256 + te, które patch zapisał w mapie sum.</summary>
        static List<string> AlgosOf(Dictionary<string, string> extra)
        {
            List<string> l = new List<string>();
            l.Add("sha256");
            foreach (string k in extra.Keys) if (k != "sha256" && Array.IndexOf(MultiHasher.All, k) >= 0) l.Add(k);
            return l;
        }

        static Dictionary<string, string> WantOf(Dictionary<string, string> extra, string sha256)
        {
            Dictionary<string, string> w = new Dictionary<string, string>(extra);
            w["sha256"] = sha256;
            return w;
        }

        static string AlgoNames(List<string> l)
        {
            List<string> n = new List<string>();
            foreach (string a in l) n.Add(MultiHasher.Label(a));
            return string.Join(", ", n.ToArray());
        }

        public static string SafeRootFolder(string name)
        {
            string n = (name ?? "").Trim();
            if (n.Length == 0 || n == "." || n == "..") return "";
            if (n.IndexOfAny(new char[] { '\\', '/', ':', '*', '?', '"', '<', '>', '|' }) >= 0) return "";
            return n;
        }

        /// <summary>Normalizuje ścieżkę z pola outPath (format v3); zła/niebezpieczna ścieżka = pusty tekst.</summary>
        public static string LayoutOf(string raw)
        {
            if (string.IsNullOrEmpty(raw)) return "";
            string[] parts = raw.Split(new char[] { '/', '\\' }, StringSplitOptions.RemoveEmptyEntries);
            List<string> ok = new List<string>();
            foreach (string p in parts)
            {
                if (p == ".") continue;
                if (p == ".." || p.IndexOf(':') >= 0) return "";
                ok.Add(p);
            }
            return string.Join("/", ok.ToArray());
        }

        static string SafeJoin(string baseDir, string rel)
        {
            string[] raw = rel.Split(new char[] { '/', '\\' }, StringSplitOptions.RemoveEmptyEntries);
            List<string> parts = new List<string>();
            foreach (string p in raw)
            {
                if (p == ".") continue;
                if (p == ".." || p.IndexOf(':') >= 0) throw new Exception("Niebezpieczna ścieżka w patchu: \"" + rel + "\"");
                parts.Add(p);
            }
            if (parts.Count == 0) throw new Exception("Pusta ścieżka w patchu: \"" + rel + "\"");
            string full = baseDir;
            foreach (string p in parts) full = System.IO.Path.Combine(full, p);
            string b = System.IO.Path.GetFullPath(baseDir).TrimEnd('\\', '/');
            string f = System.IO.Path.GetFullPath(full);
            if (!f.StartsWith(b + System.IO.Path.DirectorySeparatorChar, StringComparison.OrdinalIgnoreCase))
                throw new Exception("Ścieżka wychodzi poza folder docelowy: \"" + rel + "\"");
            return full;
        }

        static void EnsureDir(string dir)
        {
            if (!Directory.Exists(dir)) Directory.CreateDirectory(dir);
        }

        static void MoveFile(string src, string dst)
        {
            EnsureDir(System.IO.Path.GetDirectoryName(dst));
            if (File.Exists(dst)) File.Delete(dst);
            File.Move(src, dst); // między woluminami .NET kopiuje i usuwa
        }

        // ---------- odczyt patcha ----------

        static string Str(Dictionary<string, object> d, string k)
        {
            object v;
            return d.TryGetValue(k, out v) && v != null ? Convert.ToString(v) : "";
        }

        static long Num(Dictionary<string, object> d, string k)
        {
            object v;
            if (d.TryGetValue(k, out v) && v != null)
            {
                try { return Convert.ToInt64(v); } catch { return 0; }
            }
            return 0;
        }

        static bool Bool(Dictionary<string, object> d, string k)
        {
            object v;
            if (d.TryGetValue(k, out v) && v is bool) return (bool)v;
            return false;
        }

        static Dictionary<string, string> Hashes(Dictionary<string, object> d, string k)
        {
            Dictionary<string, string> r = new Dictionary<string, string>();
            object v;
            Dictionary<string, object> hd;
            if (d.TryGetValue(k, out v) && (hd = v as Dictionary<string, object>) != null)
                foreach (KeyValuePair<string, object> kv in hd) if (kv.Value != null) r[kv.Key.ToLowerInvariant()] = Convert.ToString(kv.Value).ToLowerInvariant();
            return r;
        }

        /// <summary>
        /// Otwiera archiwum patcha. Zwykły .xdp – bezpośrednio; samodzielny .exe (stopka XDPEXE01) – jako „okno” w tym pliku,
        /// więc patch NIE jest wypakowywany do %TEMP% ani nigdzie indziej.
        /// </summary>
        /// <summary>
        /// Wykrywa wymagania patcha na podstawie TYPÓW wpisów (działa też dla starszych patchy): delta = potrzebny oryginał,
        /// „bez zmian” i pełne kopie = oryginał niepotrzebny.
        /// </summary>
        public static bool NeedsOriginal(PatchManifest m)
        {
            foreach (PatchEntry e in m.Files) if (e.Type == "delta") return true;
            return false;
        }

        public static string NeedsText(PatchManifest m)
        {
            if (m.Lock != null) return "wymaga wskazanego oryginału (" + m.Lock.Files.Count + " plik(ów), " + LockMethodLabel(m.Lock.Method) + ") – bez niego się nie uruchomi";
            int delta = 0, ident = 0;
            foreach (PatchEntry e in m.Files) { if (e.Type == "delta") delta++; else if (e.Identical) ident++; }
            if (delta > 0) return "WYMAGA oryginału: " + delta + " plik(ów) to delty xdelta (potrzebne oryginalne pliki w folderze głównym)";
            if (ident > 0) return "nie wymaga oryginału (pliki „bez zmian” są odtwarzane z patcha)";
            return "nie wymaga oryginału (pełne kopie plików)";
        }

        public static ZipArchive OpenPatchZip(string patchFile)
        {
            long stubLen, payloadLen;
            if (patchFile.EndsWith(".exe", StringComparison.OrdinalIgnoreCase))
            {
                if (ReadFooter(patchFile, out stubLen, out payloadLen))
                {
                    FileStream fs = new FileStream(patchFile, FileMode.Open, FileAccess.Read, FileShare.ReadWrite, 4096);
                    try { return new ZipArchive(new WindowStream(fs, stubLen, payloadLen), ZipArchiveMode.Read); }
                    catch { fs.Dispose(); throw; }
                }
                if (IsOldFormatFile(patchFile)) throw new Exception(OldFormatMessage(patchFile));
                throw new Exception("Ten plik .exe nie zawiera wbudowanego patcha.");
            }
            return ZipFile.OpenRead(patchFile);
        }

        public static PatchManifest ReadManifest(string patchFile)
        {
            using (ZipArchive zip = OpenPatchZip(patchFile))
            {
                ZipArchiveEntry me = zip.GetEntry("manifest.json");
                if (me == null) throw new Exception("To nie jest patch w formacie XDelta Folder Patcher (brak manifest.json).");
                string json;
                using (StreamReader sr = new StreamReader(me.Open(), Encoding.UTF8)) json = sr.ReadToEnd();
                JavaScriptSerializer ser = new JavaScriptSerializer();
                ser.MaxJsonLength = int.MaxValue;
                Dictionary<string, object> root = ser.DeserializeObject(json) as Dictionary<string, object>;
                if (root == null || Str(root, "format") != "xdelta-folder-patch")
                    throw new Exception("To nie jest patch w formacie XDelta Folder Patcher.");
                PatchManifest m = new PatchManifest();
                m.Version = (int)Num(root, "version");
                if (m.Version > 5) throw new Exception("Patch utworzono nowszą wersją programu (format v" + m.Version + "). Zaktualizuj program.");
                m.Name = Str(root, "name");
                m.Description = Str(root, "description");
                m.Xdelta = Str(root, "xdelta");
                m.CreatedWith = Str(root, "createdWith");
                m.Pair = Bool(root, "pair");
                m.Standalone = Bool(root, "standalone");
                m.RootFolder = SafeRootFolder(Str(root, "rootFolder"));
                object lockObj;
                if (root.TryGetValue("lock", out lockObj) && lockObj != null) m.Lock = ParseLock(lockObj as Dictionary<string, object>);
                object opt;
                if (root.TryGetValue("options", out opt))
                {
                    Dictionary<string, object> od = opt as Dictionary<string, object>;
                    if (od != null && Num(od, "srcWindowMB") > 0) m.SrcWindowMB = (int)Num(od, "srcWindowMB");
                }
                object ck;
                if (root.TryGetValue("checksums", out ck))
                {
                    Dictionary<string, object> cd = ck as Dictionary<string, object>;
                    if (cd != null)
                    {
                        m.EntryHashes = Bool(cd, "entryHashes");
                        object al;
                        System.Collections.IEnumerable alist = cd.TryGetValue("algorithms", out al) ? al as System.Collections.IEnumerable : null;
                        if (alist != null)
                            foreach (object a in alist)
                            {
                                string an = Convert.ToString(a).ToLowerInvariant();
                                if (Array.IndexOf(MultiHasher.All, an) >= 0 && !m.Algos.Contains(an)) m.Algos.Add(an);
                            }
                    }
                }
                object files;
                System.Collections.IEnumerable list = root.TryGetValue("files", out files) ? files as System.Collections.IEnumerable : null;
                if (list == null) throw new Exception("Uszkodzony manifest patcha (brak listy plików).");
                List<string> topList = new List<string>();
                foreach (object o in list)
                {
                    Dictionary<string, object> d = o as Dictionary<string, object>;
                    if (d == null) continue;
                    PatchEntry e = new PatchEntry();
                    e.Path = Str(d, "path");
                    e.OutPath = LayoutOf(Str(d, "outPath"));
                    e.Type = Str(d, "type");
                    e.Identical = Bool(d, "identical");
                    e.Entry = Str(d, "entry");
                    e.SourceSize = Num(d, "sourceSize");
                    e.SourceSha = Str(d, "sourceSha256");
                    e.TargetSize = Num(d, "targetSize");
                    e.TargetSha = Str(d, "targetSha256");
                    e.PatchSize = Num(d, "patchSize");
                    e.EntrySha = Str(d, "entrySha256");
                    e.SourceHashes = Hashes(d, "sourceHashes");
                    e.TargetHashes = Hashes(d, "targetHashes");
                    foreach (string k in e.SourceHashes.Keys) if (Array.IndexOf(MultiHasher.All, k) >= 0 && !m.Algos.Contains(k)) m.Algos.Add(k);
                    foreach (string k in e.TargetHashes.Keys) if (Array.IndexOf(MultiHasher.All, k) >= 0 && !m.Algos.Contains(k)) m.Algos.Add(k);
                    m.Files.Add(e);
                    if (e.OutPath.Length > 0)
                    {
                        m.HasLayout = true;
                        int slash = e.OutPath.IndexOf('/');
                        if (slash > 0)
                        {
                            string top = e.OutPath.Substring(0, slash);
                            if (!topList.Contains(top)) topList.Add(top);
                        }
                    }
                }
                topList.Sort(StringComparer.OrdinalIgnoreCase);
                m.LayoutTop = string.Join(", ", topList.ToArray());
                return m;
            }
        }

        // ---------- skanowanie i dopasowanie po strukturze ----------

        List<FileRec> Walk(string root)
        {
            List<FileRec> res = new List<FileRec>();
            Stack<string> stack = new Stack<string>();
            stack.Push("");
            while (stack.Count > 0)
            {
                Check();
                string relDir = stack.Pop();
                string absDir = relDir.Length == 0 ? root : System.IO.Path.Combine(root, relDir.Replace('/', System.IO.Path.DirectorySeparatorChar));
                FileSystemInfo[] items;
                try { items = new DirectoryInfo(absDir).GetFileSystemInfos(); }
                catch (Exception ex) { Log("warn", "Nie można odczytać folderu: " + absDir + " (" + ex.Message + ")"); continue; }
                foreach (FileSystemInfo it in items)
                {
                    string name = it.Name;
                    string rel = relDir.Length == 0 ? name : relDir + "/" + name;
                    bool isDir = (it.Attributes & FileAttributes.Directory) != 0;
                    if (isDir)
                    {
                        if ((it.Attributes & FileAttributes.ReparsePoint) != 0) continue;
                        if (name.StartsWith(".xdp-work-", StringComparison.OrdinalIgnoreCase)) continue;
                        if (name.Equals(".xdp-ascii", StringComparison.OrdinalIgnoreCase)) continue;
                        if (name.Equals("_xdp_backup", StringComparison.OrdinalIgnoreCase)) continue;
                        if (skipDir != null && string.Equals(it.FullName.TrimEnd('\\', '/'), skipDir, StringComparison.OrdinalIgnoreCase)) continue;
                        stack.Push(rel);
                    }
                    else
                    {
                        if (name.Equals("Thumbs.db", StringComparison.OrdinalIgnoreCase) ||
                            name.Equals("desktop.ini", StringComparison.OrdinalIgnoreCase) ||
                            name.Equals(".DS_Store", StringComparison.OrdinalIgnoreCase)) continue;
                        FileInfo fi = it as FileInfo;
                        if (fi == null) continue;
                        FileRec r = new FileRec();
                        r.Rel = rel;
                        r.Abs = fi.FullName;
                        r.Size = fi.Length;
                        r.Parts = rel.Split('/');
                        r.LParts = new string[r.Parts.Length];
                        for (int i = 0; i < r.Parts.Length; i++) r.LParts[i] = r.Parts[i].ToLowerInvariant();
                        res.Add(r);
                    }
                }
            }
            return res;
        }

        class Found
        {
            public string[] Parts;
            public int Common;
            public bool Exact;
            public List<FileRec> Cands = new List<FileRec>();
        }

        static string Prefix(string[] parts, int common)
        {
            int n = parts.Length - common;
            if (n <= 0) return "";
            return string.Join("/", parts, 0, n);
        }

        static string VoteKey(string[] parts, FileRec f, int common)
        {
            return Prefix(parts, common) + "\u0000" + Prefix(f.Parts, common);
        }

        static string MapPath(string rel, string from, string to, bool hasOffset)
        {
            if (!hasOffset) return rel;
            if (from.Length == 0) return to.Length > 0 ? to + "/" + rel : rel;
            if (rel.StartsWith(from + "/", StringComparison.OrdinalIgnoreCase))
            {
                string rest = rel.Substring(from.Length + 1);
                return to.Length > 0 ? to + "/" + rest : rest;
            }
            return rel;
        }

        class MatchOutcome
        {
            public Dictionary<PatchEntry, Found> Found = new Dictionary<PatchEntry, Found>();
            public Dictionary<string, int> Votes = new Dictionary<string, int>();
            public string OffFrom = "", OffTo = "";
            public bool HasOffset;
        }

        /// <summary>Dopasowuje wpisy (ścieżki) do plików z folderu po „ogonie” ścieżki i głosuje nad przesunięciem prefiksu.</summary>
        MatchOutcome MatchEntries(List<PatchEntry> toMatch, List<FileRec> rootFiles)
        {
            Dictionary<string, List<FileRec>> byName = new Dictionary<string, List<FileRec>>();
            foreach (FileRec f in rootFiles)
            {
                string key = f.LParts[f.LParts.Length - 1];
                List<FileRec> arr;
                if (!byName.TryGetValue(key, out arr)) { arr = new List<FileRec>(); byName[key] = arr; }
                arr.Add(f);
            }

            MatchOutcome mo = new MatchOutcome();
            foreach (PatchEntry e in toMatch)
            {
                Check();
                Found fd = new Found();
                fd.Parts = e.Path.Split(new char[] { '/', '\\' }, StringSplitOptions.RemoveEmptyEntries);
                string[] lower = new string[fd.Parts.Length];
                for (int i = 0; i < lower.Length; i++) lower[i] = fd.Parts[i].ToLowerInvariant();
                List<FileRec> cands;
                if (lower.Length > 0 && byName.TryGetValue(lower[lower.Length - 1], out cands))
                {
                    int best = 0;
                    List<FileRec> winners = new List<FileRec>();
                    foreach (FileRec f in cands)
                    {
                        int n = 0;
                        while (n < lower.Length && n < f.LParts.Length && lower[lower.Length - 1 - n] == f.LParts[f.LParts.Length - 1 - n]) n++;
                        if (n > best) { best = n; winners = new List<FileRec>(); winners.Add(f); }
                        else if (n == best && n > 0) winners.Add(f);
                    }
                    FileRec exactOne = null;
                    foreach (FileRec f in winners)
                        if (best == lower.Length && f.LParts.Length == lower.Length) { exactOne = f; break; }
                    fd.Common = best;
                    fd.Exact = exactOne != null;
                    if (exactOne != null) fd.Cands.Add(exactOne); else fd.Cands.AddRange(winners);
                }
                mo.Found[e] = fd;
                if (fd.Cands.Count == 1 && fd.Common > 0)
                {
                    string k = VoteKey(fd.Parts, fd.Cands[0], fd.Common);
                    int cur;
                    mo.Votes.TryGetValue(k, out cur);
                    mo.Votes[k] = cur + 1;
                }
            }

            // najczęstsze przesunięcie prefiksu (dla plików bez odpowiednika)
            int bestN = 0;
            foreach (KeyValuePair<string, int> kv in mo.Votes)
            {
                if (kv.Value > bestN)
                {
                    bestN = kv.Value;
                    string[] ft = kv.Key.Split('\u0000');
                    mo.OffFrom = ft[0];
                    mo.OffTo = ft.Length > 1 ? ft[1] : "";
                    mo.HasOffset = true;
                }
            }
            return mo;
        }

        /// <summary>Wybiera plik z kandydatów (przy remisie – według głosów przesunięcia); status: exact | suffix | ambiguous.</summary>
        static FileRec PickCandidate(Found fd, Dictionary<string, int> votes, out string status)
        {
            FileRec pick = fd.Cands[0];
            status = fd.Exact ? "exact" : "suffix";
            if (fd.Cands.Count > 1)
            {
                int bestV = -1;
                bool tie = false;
                foreach (FileRec c in fd.Cands)
                {
                    int v;
                    votes.TryGetValue(VoteKey(fd.Parts, c, fd.Common), out v);
                    if (v > bestV) { bestV = v; pick = c; tie = false; }
                    else if (v == bestV) tie = true;
                }
                if (tie) status = "ambiguous";
            }
            return pick;
        }

        /// <summary>
        /// (1.9.0) Oryginał = POJEDYNCZY PLIK. Wybiera wpis patcha pasujący do pliku: 1) ta sama nazwa (przy kilku wpisach
        /// rozstrzyga SHA-256 źródła/wyniku), 2) inna nazwa → po sumie SHA-256, 3) patch ma dokładnie jeden wpis do dopasowania → ten wpis.
        /// </summary>
        PatchEntry MatchSingleFile(List<PatchEntry> toMatch, FileRec f)
        {
            string lname = f.LParts[f.LParts.Length - 1];
            List<PatchEntry> chosen = new List<PatchEntry>();
            foreach (PatchEntry e in toMatch)
            {
                string[] parts = e.Path.Split(new char[] { '/', '\\' }, StringSplitOptions.RemoveEmptyEntries);
                if (parts.Length > 0 && parts[parts.Length - 1].ToLowerInvariant() == lname) chosen.Add(e);
            }
            string how = "nazwa";
            string sha = null;
            if (chosen.Count > 1 || chosen.Count == 0)
            {
                sha = HashFile(f.Abs, null);
                List<PatchEntry> bySum = new List<PatchEntry>();
                foreach (PatchEntry e in (chosen.Count > 1 ? chosen : toMatch))
                    if (e.SourceSha == sha || e.TargetSha == sha) bySum.Add(e);
                if (chosen.Count == 0)
                {
                    how = "suma SHA-256";
                    chosen = bySum;
                    if (chosen.Count == 0 && toMatch.Count == 1) { chosen = new List<PatchEntry>(toMatch); how = "jedyny wpis patcha"; }
                }
                else if (bySum.Count > 0) chosen = bySum;
            }
            if (chosen.Count == 0)
            {
                if (toMatch.Count > 0) Log("warn", "Plik „" + f.Rel + "” nie pasuje do żadnego wpisu patcha (ani nazwą, ani sumą SHA-256).");
                return null;
            }
            Log("info", "Oryginał to pojedynczy plik „" + f.Rel + "” – dopasowano do wpisu „" + chosen[0].Path + "” (" + how + ")");
            return chosen[0];
        }

        List<PlanRow> Plan(PatchManifest m, string rootDir, string rootFile)
        {
            List<FileRec> rootFiles = new List<FileRec>();
            if (!string.IsNullOrEmpty(rootFile))
            {
                // (1.9.0) oryginał = pojedynczy plik – bez skanowania folderu
                FileInfo fi1 = new FileInfo(rootFile);
                FileRec fr = new FileRec();
                fr.Rel = fi1.Name;
                fr.Abs = fi1.FullName;
                fr.Size = fi1.Length;
                fr.Parts = new string[] { fi1.Name };
                fr.LParts = new string[] { fi1.Name.ToLowerInvariant() };
                List<PatchEntry> single = new List<PatchEntry>();
                foreach (PatchEntry e in m.Files) if (e.Type == "delta" || e.Identical) single.Add(e);
                PatchEntry picked = MatchSingleFile(single, fr);
                List<PlanRow> srows = new List<PlanRow>();
                foreach (PatchEntry e in m.Files)
                {
                    PlanRow row = new PlanRow();
                    row.E = e;
                    if (e == picked)
                    {
                        row.Status = string.Equals(e.Path, fr.Rel, StringComparison.OrdinalIgnoreCase) ? "exact" : "suffix";
                        row.Root = fr;
                        row.OutRel = fr.Rel;
                    }
                    else if (e.Type == "delta") { row.Status = "missing"; }
                    else { row.Status = "add"; row.OutRel = e.Path; }
                    srows.Add(row);
                }
                return srows;
            }
            if (!string.IsNullOrEmpty(rootDir))
            {
                Report(0, "Skanowanie folderu głównego…", true);
                rootFiles = Walk(rootDir);
            }

            // wpisy wymagające dopasowania: delty oraz pliki „bez zmian”
            List<PatchEntry> toMatch = new List<PatchEntry>();
            foreach (PatchEntry e in m.Files) if (e.Type == "delta" || e.Identical) toMatch.Add(e);
            MatchOutcome mo = MatchEntries(toMatch, rootFiles);

            List<PlanRow> rows = new List<PlanRow>();
            foreach (PatchEntry e in m.Files)
            {
                PlanRow row = new PlanRow();
                row.E = e;
                Found fd;
                bool matchable = e.Type == "delta" || e.Identical;
                if (!matchable)
                {
                    row.Status = "add";
                    row.OutRel = MapPath(e.Path, mo.OffFrom, mo.OffTo, mo.HasOffset);
                    rows.Add(row);
                    continue;
                }
                mo.Found.TryGetValue(e, out fd);
                if (fd == null || fd.Cands.Count == 0 || fd.Common == 0)
                {
                    if (e.Identical) { row.Status = "add"; row.OutRel = MapPath(e.Path, mo.OffFrom, mo.OffTo, mo.HasOffset); }
                    else row.Status = "missing";
                    rows.Add(row);
                    continue;
                }
                string status;
                FileRec pick = PickCandidate(fd, mo.Votes, out status);
                row.Status = status;
                row.Root = pick;
                row.OutRel = pick.Rel;
                rows.Add(row);
            }
            return rows;
        }

        // ---------- samodzielny patcher .exe / plik wykonawczy z weryfikacją oryginału ----------
        // Stopka 16 B (zgodnie z electron/core/exe.cjs): [int64 LE: długość payloadu]["znacznik"]
        //   XDPEXE01: [ten program][plik .xdp][len][XDPEXE01]
        //   XDPEXE03: [ten program][plik .xdp][opis oryginału JSON][int64 LE: długość .xdp][len][XDPEXE03]   (1.10.0)

        public const string FooterMagic = "XDPEXE01";
        /// <summary>3. rodzaj patcha (1.10.0): plik wykonawczy z opisem oryginału (patch + lista plików oryginału).</summary>
        public const string FooterMagicLock = "XDPEXE03";
        const string FooterMagicOld = "XDPEXE02"; // dawny format z 1.8–1.9 – tylko rozpoznawany (czytelny błąd)
        public const int FooterSize = 16;

        /// <summary>True, gdy plik ma dopisany patch (stubLen = długość samego programu, payloadLen = długość patcha .xdp).</summary>
        public static bool ReadFooter(string file, out long stubLen, out long payloadLen)
        {
            long lockLen;
            return ReadFooterEx(file, out stubLen, out payloadLen, out lockLen);
        }

        /// <summary>Jak ReadFooter, a dla XDPEXE03 dodatkowo długość opisu oryginału (lockLen &gt; 0).</summary>
        public static bool ReadFooterEx(string file, out long stubLen, out long payloadLen, out long lockLen)
        {
            stubLen = 0;
            payloadLen = 0;
            lockLen = 0;
            using (FileStream fs = new FileStream(file, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
            {
                if (fs.Length < FooterSize + 4) return false;
                fs.Seek(fs.Length - FooterSize, SeekOrigin.Begin);
                byte[] f = new byte[FooterSize];
                if (!ReadFully(fs, f, FooterSize)) return false;
                string magic = Encoding.ASCII.GetString(f, 8, 8);
                if (magic != FooterMagic && magic != FooterMagicLock) return false;
                long total = BitConverter.ToInt64(f, 0);
                if (total <= 0 || total > fs.Length - FooterSize) return false;
                long start = fs.Length - FooterSize - total;
                if (magic == FooterMagic)
                {
                    payloadLen = total;
                    stubLen = start;
                    return true;
                }
                if (total < 9) return false;
                fs.Seek(fs.Length - FooterSize - 8, SeekOrigin.Begin);
                byte[] lb = new byte[8];
                if (!ReadFully(fs, lb, 8)) return false;
                long xdp = BitConverter.ToInt64(lb, 0);
                if (xdp <= 0 || xdp > total - 8) return false;
                payloadLen = xdp;
                lockLen = total - 8 - xdp;
                stubLen = start;
                return true;
            }
        }

        static bool ReadFully(Stream fs, byte[] buf, int count)
        {
            int got = 0;
            while (got < count)
            {
                int n = fs.Read(buf, got, count - got);
                if (n <= 0) return false;
                got += n;
            }
            return true;
        }

        /// <summary>True, gdy plik ma stopkę z 1.8–1.9 (XDPEXE02) – ten format nie jest już obsługiwany.</summary>
        public static bool IsOldFormatFile(string file)
        {
            try
            {
                using (FileStream fs = new FileStream(file, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
                {
                    if (fs.Length < FooterSize + 4) return false;
                    fs.Seek(fs.Length - FooterSize, SeekOrigin.Begin);
                    byte[] f = new byte[FooterSize];
                    if (!ReadFully(fs, f, FooterSize)) return false;
                    return Encoding.ASCII.GetString(f, 8, 8) == FooterMagicOld;
                }
            }
            catch { return false; }
        }

        public static string OldFormatMessage(string file)
        {
            return "Plik „" + System.IO.Path.GetFileName(file) + "” pochodzi ze starszej wersji programu (1.8–1.9, format XDPEXE02) i nie zawiera patcha. "
                + "Zbuduj patch ponownie (rodzaj „Oryginał inny + zmodyfikowane pliki”) albo użyj zwykłego pliku .xdp.";
        }

        /// <summary>
        /// Opis oryginału wymaganego przez patch: z manifestu (3. rodzaj „oryginał inny + zmodyfikowane pliki”, tylko .xdp)
        /// albo – dla zgodności wstecznej – z pliku wykonawczego (stopka XDPEXE03). Null = patch nie wymaga zgodnego oryginału.
        /// </summary>
        public static OriginalLock ReadLock(string file)
        {
            OriginalLock fromExe = ReadExeLock(file);
            if (fromExe != null) return fromExe;
            return ReadManifest(file).Lock;
        }

        /// <summary>Czyta opis oryginału z pliku wykonawczego (XDPEXE03). Zwraca null dla zwykłego .xdp / samodzielnego patchera bez opisu.</summary>
        static OriginalLock ReadExeLock(string file)
        {
            if (!file.EndsWith(".exe", StringComparison.OrdinalIgnoreCase)) return null;
            long stubLen, payloadLen, lockLen;
            if (!ReadFooterEx(file, out stubLen, out payloadLen, out lockLen) || lockLen <= 0) return null;
            byte[] buf = new byte[lockLen];
            using (FileStream fs = new FileStream(file, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
            {
                fs.Seek(stubLen + payloadLen, SeekOrigin.Begin);
                if (!ReadFully(fs, buf, buf.Length)) throw new Exception("Opis oryginału w pliku .exe jest uszkodzony (niepełny).");
            }
            JavaScriptSerializer ser = new JavaScriptSerializer();
            ser.MaxJsonLength = int.MaxValue;
            Dictionary<string, object> d;
            try { d = ser.DeserializeObject(Encoding.UTF8.GetString(buf, 0, buf.Length)) as Dictionary<string, object>; }
            catch (Exception ex) { throw new Exception("Opis oryginału w pliku .exe jest uszkodzony: " + ex.Message); }
            return ParseLock(d);
        }

        /// <summary>Opis oryginału z JSON-a (manifest.lock albo opis w .exe) – ten sam format co electron/core/lock.cjs.</summary>
        static OriginalLock ParseLock(Dictionary<string, object> d)
        {
            if (d == null || Str(d, "kind") != "xdp-original") throw new Exception("Opis oryginału w patchu jest nieprawidłowy (brak znacznika „xdp-original”).");
            OriginalLock lk = new OriginalLock();
            lk.Method = Str(d, "method") == "size" ? "size" : "sha256";
            lk.RootType = Str(d, "rootType") == "file" ? "file" : "folder";
            lk.RootName = Str(d, "rootName");
            object files;
            System.Collections.IEnumerable list = d.TryGetValue("files", out files) ? files as System.Collections.IEnumerable : null;
            if (list != null)
                foreach (object o in list)
                {
                    Dictionary<string, object> fd = o as Dictionary<string, object>;
                    if (fd == null) continue;
                    LockFile lf = new LockFile();
                    lf.Path = Str(fd, "path").Replace('\\', '/');
                    lf.Size = Num(fd, "size");
                    lf.Sha256 = Str(fd, "sha256").ToLowerInvariant();
                    lk.Files.Add(lf);
                }
            if (lk.Files.Count == 0) throw new Exception("Opis oryginału w patchu jest pusty.");
            return lk;
        }

        public static string LockMethodLabel(string method)
        {
            return method == "size" ? "rozmiar plików (szybko)" : "suma kontrolna SHA-256";
        }

        const string NeedsOriginalMessage = "Ten patcher wymaga wskazania oryginału (folder albo plik) – jego zgodność jest sprawdzana przed zastosowaniem patcha.";

        static int TailLen(string[] a, string[] b)
        {
            int n = 0;
            while (n < a.Length && n < b.Length && a[a.Length - 1 - n] == b[b.Length - 1 - n]) n++;
            return n;
        }

        static string[] LowerParts(string rel)
        {
            string[] p = rel.Split('/');
            for (int i = 0; i < p.Length; i++) p[i] = p[i].ToLowerInvariant();
            return p;
        }

        bool SameAsLock(FileRec f, LockFile e, bool useHash, Dictionary<string, string> cache)
        {
            if (f.Size != e.Size) return false;
            if (!useHash) return true;
            string h;
            if (!cache.TryGetValue(f.Abs, out h)) { h = HashFile(f.Abs, null); cache[f.Abs] = h; }
            return h == e.Sha256;
        }

        /// <summary>
        /// (1.10.0) Porównuje wskazany oryginał (folder albo pojedynczy plik) z opisem zapisanym w pliku wykonawczym.
        /// Zasady dopasowania są identyczne jak w electron/core/lock.cjs → verify:
        ///  folder – dla każdego wpisu pliki o tej samej nazwie z najdłuższym wspólnym ogonem ścieżki; zgodny, gdy którykolwiek kandydat ma ten sam rozmiar (i sumę);
        ///  plik – zgodność z którymkolwiek wpisem (ta sama nazwa albo – przy innej nazwie – ten sam rozmiar i suma).
        /// </summary>
        public OriginalCheck VerifyOriginal(OriginalLock lk, string rootDir, string rootFile)
        {
            bool useHash = lk.Method == "sha256";
            string label = LockMethodLabel(lk.Method);
            List<FileRec> files = new List<FileRec>();
            if (rootFile != null)
            {
                FileInfo fi = new FileInfo(rootFile);
                FileRec r = new FileRec();
                r.Rel = fi.Name; r.Abs = fi.FullName; r.Size = fi.Length;
                r.Parts = new string[] { fi.Name };
                r.LParts = new string[] { fi.Name.ToLowerInvariant() };
                files.Add(r);
            }
            else
            {
                Report(0, "Sprawdzanie oryginału – skanowanie…", true);
                skipDir = null;
                files = Walk(rootDir);
            }
            Dictionary<string, List<FileRec>> byName = new Dictionary<string, List<FileRec>>();
            foreach (FileRec f in files)
            {
                string k = f.LParts[f.LParts.Length - 1];
                List<FileRec> arr;
                if (!byName.TryGetValue(k, out arr)) { arr = new List<FileRec>(); byName[k] = arr; }
                arr.Add(f);
            }
            Dictionary<string, string> cache = new Dictionary<string, string>();
            List<string> problems = new List<string>();
            int total = lk.Files.Count, verified = 0, checkedN = 0, seen = 0;
            if (rootFile != null)
            {
                FileRec f = files[0];
                string fl = f.LParts[0];
                LockFile hit = null, named0 = null;
                bool anyNamed = false;
                foreach (LockFile e in lk.Files)
                {
                    string[] ep = LowerParts(e.Path);
                    if (ep[ep.Length - 1] != fl) continue;
                    anyNamed = true;
                    if (named0 == null) named0 = e;
                    if (hit == null && SameAsLock(f, e, useHash, cache)) hit = e;
                }
                if (hit == null && !anyNamed)
                    foreach (LockFile e in lk.Files)
                        if (hit == null && e.Size == f.Size && SameAsLock(f, e, useHash, cache)) hit = e;
                checkedN = 1;
                if (hit != null) verified = 1;
                else if (named0 != null)
                    problems.Add(f.Rel + " – ten plik nie jest tym, który wskazano przy budowie patcha");
                else
                    problems.Add(f.Rel + " – plik nie występuje na liście oryginału tego patcha");
            }
            else
            {
                foreach (LockFile e in lk.Files)
                {
                    Check();
                    seen++;
                    Report((double)seen / Math.Max(1, total), (useHash ? "Sprawdzanie sum kontrolnych oryginału: " : "Sprawdzanie rozmiarów oryginału: ") + e.Path, false);
                    checkedN++;
                    string[] el = LowerParts(e.Path);
                    List<FileRec> cands;
                    if (!byName.TryGetValue(el[el.Length - 1], out cands) || cands.Count == 0)
                    {
                        problems.Add(e.Path + " – brak pliku w wskazanym oryginale");
                        continue;
                    }
                    int best = 0;
                    foreach (FileRec c in cands) best = Math.Max(best, TailLen(el, c.LParts));
                    List<FileRec> tier = new List<FileRec>();
                    foreach (FileRec c in cands) if (TailLen(el, c.LParts) == best) tier.Add(c);
                    bool ok = false;
                    bool sizeAny = false;
                    foreach (FileRec c in tier)
                    {
                        if (c.Size == e.Size) sizeAny = true;
                        if (SameAsLock(c, e, useHash, cache)) { ok = true; break; }
                    }
                    if (ok) verified++;
                    else if (!sizeAny) problems.Add(e.Path + " – inny rozmiar (jest " + tier[0].Size + " B, powinno być " + e.Size + " B)");
                    else problems.Add(e.Path + " – inna zawartość (suma SHA-256 się nie zgadza)");
                }
            }
            OriginalCheck oc = new OriginalCheck();
            oc.Total = total; oc.Checked = checkedN; oc.Verified = verified; oc.ProblemCount = problems.Count;
            oc.Ok = problems.Count == 0;
            if (oc.Ok)
                oc.Message = rootFile != null
                    ? "Oryginał zgodny – wskazany plik jest jednym z plików, do których zbudowano patch (" + label + ")."
                    : "Oryginał zgodny – sprawdzono " + verified + " z " + total + " plików (" + label + ").";
            else
            {
                StringBuilder sb = new StringBuilder();
                sb.Append("Wskazany oryginał nie jest zgodny z tym, do którego zbudowano patch (" + label + "): "
                    + problems.Count + " z " + checkedN + " sprawdzanych " + (rootFile != null ? "plików" : "wpisów") + " nie pasuje.");
                for (int i = 0; i < problems.Count && i < 5; i++) sb.Append("\n• " + problems[i]);
                if (problems.Count > 5) sb.Append("\n… i " + (problems.Count - 5) + " kolejnych.");
                oc.Message = sb.ToString();
            }
            return oc;
        }

        /// <summary>
        /// (1.10.0) Zgodność wskazanego oryginału (folder albo plik) z patchem – pokazywana POD polem „Oryginał”, bez stosowania patcha:
        /// patch z opisem oryginału → porównanie z opisem; patch z deltami / plikami „bez zmian” → sumy SHA-256 dopasowanych plików
        /// (zgodny / już załatany / zła wersja / brak); patch bez delt → oryginał niepotrzebny. Zasady jak w electron/core/apply.cjs → verifyOriginal.
        /// </summary>
        public OriginalCheck CheckOriginalCompat(string patchFile, string rootPath)
        {
            OriginalCheck r = new OriginalCheck();
            string rootDir = null, rootFile = null;
            if (Directory.Exists(rootPath)) rootDir = rootPath;
            else if (File.Exists(rootPath)) { rootFile = System.IO.Path.GetFullPath(rootPath); rootDir = System.IO.Path.GetDirectoryName(rootFile); }
            else { r.Kind = "none"; r.State = "bad"; r.Message = "Wskazany folder lub plik nie istnieje."; return r; }
            PatchManifest m = ReadManifest(patchFile);
            OriginalLock lk = ReadLock(patchFile);
            if (lk != null)
            {
                OriginalCheck oc = VerifyOriginal(lk, rootDir, rootFile);
                oc.Kind = "lock";
                oc.State = oc.Ok ? "ok" : "bad";
                oc.Wrong = oc.ProblemCount;
                return oc;
            }
            bool anyIdentical = false;
            foreach (PatchEntry e in m.Files) if (e.Identical) anyIdentical = true;
            if (!NeedsOriginal(m) && !anyIdentical)
            {
                r.Kind = "none"; r.State = "none"; r.Ok = true;
                r.Message = "Ten patch nie wymaga oryginału – pole można zostawić puste.";
                return r;
            }
            skipDir = null;
            List<PlanRow> rows = Plan(m, rootDir, rootFile);
            List<PlanRow> need = new List<PlanRow>();
            foreach (PlanRow row in rows)
            {
                if (row.E.Type != "delta" && !row.E.Identical) continue;
                if (row.E.Identical && row.Root == null) continue; // „bez zmian” bez pliku w oryginale – odtworzone z patcha, nie liczy się
                need.Add(row);
            }
            int verified = 0, already = 0, wrong = 0, missing = 0, chk = 0;
            List<string> problems = new List<string>();
            for (int i = 0; i < need.Count; i++)
            {
                Check();
                PlanRow row = need[i];
                PatchEntry e = row.E;
                if (row.Root == null)
                {
                    if (rootFile != null) continue; // pojedynczy plik pasuje najwyżej do jednego wpisu
                    missing++; chk++;
                    problems.Add(e.Path + " – brak pliku w wskazanym oryginale");
                    continue;
                }
                chk++;
                long want = e.Identical ? e.TargetSize : e.SourceSize;
                string state;
                if (row.Root.Size != want && row.Root.Size != e.TargetSize) state = "size";
                else
                {
                    Report((double)i / Math.Max(1, need.Count), "Sprawdzanie sum SHA-256 oryginału: " + row.Root.Rel, false);
                    string h = HashFile(row.Root.Abs, null);
                    string src = e.SourceSha.Length > 0 ? e.SourceSha : e.TargetSha;
                    if (h == src) state = "ok";
                    else if (e.TargetSha.Length > 0 && h == e.TargetSha) state = "already";
                    else state = "hash";
                }
                if (state == "ok") verified++;
                else if (state == "already") already++;
                else
                {
                    wrong++;
                    problems.Add(e.Path + (state == "size" ? " – inny rozmiar (jest " + row.Root.Size + " B, powinno być " + want + " B)" : " – inna wersja pliku (suma SHA-256 się nie zgadza)"));
                }
            }
            r.Kind = "delta";
            r.Total = need.Count; r.Checked = chk; r.Verified = verified; r.Already = already; r.Wrong = wrong; r.Missing = missing; r.ProblemCount = problems.Count;
            r.Ok = chk > 0 && wrong == 0 && missing == 0;
            if (chk == 0) { r.State = "none-matched"; r.Message = "Wskazany oryginał nie pasuje do żadnego pliku z tego patcha (brak dopasowania po nazwie ani sumie SHA-256)."; }
            else if (r.Ok && already == chk) { r.State = "already"; r.Message = "Pliki są już załatane (" + already + " z " + chk + ") – suma SHA-256 zgadza się z wynikiem patcha."; }
            else if (r.Ok) { r.State = "ok"; r.Message = "Zgodny z patchem – suma SHA-256 zgadza się dla " + (verified + already) + " z " + chk + " plików" + (already > 0 ? " (w tym " + already + " już załatanych)" : "") + "."; }
            else
            {
                r.State = "bad";
                StringBuilder sb = new StringBuilder();
                sb.Append("Niezgodny z patchem – ");
                if (wrong > 0) sb.Append(wrong + " z inną wersją");
                if (wrong > 0 && missing > 0) sb.Append(", ");
                if (missing > 0) sb.Append(missing + " brakujących");
                sb.Append(" (sprawdzono " + chk + " plików, zgodnych " + (verified + already) + ").");
                for (int k = 0; k < problems.Count && k < 3; k++) sb.Append("\n• " + problems[k]);
                if (problems.Count > 3) sb.Append("\n… i " + (problems.Count - 3) + " kolejnych.");
                r.Message = sb.ToString();
            }
            return r;
        }

        static void CopyRange(Stream dst, string file, long start, long count)
        {
            using (FileStream fs = new FileStream(file, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
            {
                fs.Seek(start, SeekOrigin.Begin);
                byte[] buf = new byte[1024 * 1024];
                long left = count;
                while (left > 0)
                {
                    int n = fs.Read(buf, 0, (int)Math.Min((long)buf.Length, left));
                    if (n <= 0) throw new Exception("Nieoczekiwany koniec pliku: " + file);
                    dst.Write(buf, 0, n);
                    left -= n;
                }
            }
        }

        /// <summary>Jawne wypakowanie dopisanego patcha z pliku .exe do zwykłego pliku .xdp w miejscu wskazanym przez użytkownika (praca programu tego nie wymaga).</summary>
        public static string ExtractPayload(string exeFile, string outFile)
        {
            long stubLen, payloadLen;
            if (!ReadFooter(exeFile, out stubLen, out payloadLen)) throw new Exception("Ten plik nie zawiera wbudowanego patcha.");
            EnsureDir(System.IO.Path.GetDirectoryName(System.IO.Path.GetFullPath(outFile)));
            using (FileStream o = new FileStream(outFile, FileMode.Create, FileAccess.Write))
                CopyRange(o, exeFile, stubLen, payloadLen);
            return outFile;
        }

        /// <summary>Tworzy samodzielny patcher: kopia TEGO programu (bez ewentualnego wbudowanego patcha) + plik .xdp + stopka XDPEXE01.</summary>
        public static void MakeSelfExtractor(string patchFile, string outExe)
        {
            MakeSelfExtractor(patchFile, outExe, null);
        }

        /// <summary>
        /// Tworzy samodzielny patcher; z opisem oryginału (`lk` ≠ null) powstaje PLIK WYKONAWCZY z weryfikacją oryginału (3. rodzaj patcha, XDPEXE03):
        /// [program][.xdp][opis oryginału JSON][int64: długość .xdp][len][XDPEXE03].
        /// </summary>
        public static void MakeSelfExtractor(string patchFile, string outExe, OriginalLock lk)
        {
            string self = Assembly.GetExecutingAssembly().Location;
            if (string.Equals(System.IO.Path.GetFullPath(self), System.IO.Path.GetFullPath(outExe), StringComparison.OrdinalIgnoreCase))
                throw new Exception("Nie można nadpisać uruchomionego programu – wybierz inną nazwę pliku.");
            long selfLen = OwnStubLength(self);
            long patchLen = new FileInfo(patchFile).Length;
            long patchStart = 0;
            long pStub, pPayload;
            // źródłem może być inny samodzielny .exe – bierzemy wtedy tylko jego wbudowany patch (bez opisu oryginału)
            if (patchFile.EndsWith(".exe", StringComparison.OrdinalIgnoreCase))
            {
                if (ReadFooter(patchFile, out pStub, out pPayload)) { patchStart = pStub; patchLen = pPayload; }
                else if (IsOldFormatFile(patchFile)) throw new Exception(OldFormatMessage(patchFile));
            }
            if (patchLen <= 0) throw new Exception("Plik patcha jest pusty.");
            byte[] lockBytes = lk != null ? Encoding.UTF8.GetBytes(LockToJson(lk)) : null;
            EnsureDir(System.IO.Path.GetDirectoryName(System.IO.Path.GetFullPath(outExe)));
            string tmp = outExe + ".tmp";
            try
            {
                using (FileStream o = new FileStream(tmp, FileMode.Create, FileAccess.Write))
                {
                    CopyRange(o, self, 0, selfLen);
                    CopyRange(o, patchFile, patchStart, patchLen);
                    if (lockBytes != null)
                    {
                        o.Write(lockBytes, 0, lockBytes.Length);
                        o.Write(BitConverter.GetBytes(patchLen), 0, 8);
                        o.Write(BitConverter.GetBytes(patchLen + lockBytes.Length + 8), 0, 8);
                        byte[] mg3 = Encoding.ASCII.GetBytes(FooterMagicLock);
                        o.Write(mg3, 0, mg3.Length);
                    }
                    else
                    {
                        byte[] len = BitConverter.GetBytes(patchLen);
                        o.Write(len, 0, 8);
                        byte[] mg = Encoding.ASCII.GetBytes(FooterMagic);
                        o.Write(mg, 0, mg.Length);
                    }
                }
                if (File.Exists(outExe)) File.Delete(outExe);
                File.Move(tmp, outExe);
            }
            catch
            {
                try { if (File.Exists(tmp)) File.Delete(tmp); } catch { }
                throw;
            }
        }

        /// <summary>Długość samego programu (bez ewentualnego dopisanego patcha).</summary>
        static long OwnStubLength(string self)
        {
            long len = new FileInfo(self).Length;
            long s, p;
            if (ReadFooter(self, out s, out p)) return s;
            return len;
        }

        /// <summary>Opis oryginału jako słownik (format: patrz electron/core/lock.cjs) – trafia do manifest.lock (albo do JSON-a w .exe).</summary>
        static Dictionary<string, object> LockToDict(OriginalLock lk)
        {
            Dictionary<string, object> d = new Dictionary<string, object>();
            d["kind"] = "xdp-original";
            d["version"] = 1;
            d["method"] = lk.Method == "size" ? "size" : "sha256";
            d["rootType"] = lk.RootType == "file" ? "file" : "folder";
            d["rootName"] = lk.RootName ?? "";
            d["createdAt"] = DateTime.UtcNow.ToString("yyyy-MM-dd'T'HH:mm:ss.fff'Z'");
            d["createdWith"] = "XDelta Folder Patcher (Lite)";
            List<object> list = new List<object>();
            List<LockFile> sorted = new List<LockFile>(lk.Files);
            sorted.Sort(delegate(LockFile x, LockFile y) { return string.CompareOrdinal(x.Path, y.Path); });
            foreach (LockFile f in sorted)
            {
                Dictionary<string, object> fd = new Dictionary<string, object>();
                fd["path"] = f.Path;
                fd["size"] = f.Size;
                if (f.Sha256.Length > 0) fd["sha256"] = f.Sha256;
                list.Add(fd);
            }
            d["files"] = list;
            return d;
        }

        static string LockToJson(OriginalLock lk)
        {
            JavaScriptSerializer ser = new JavaScriptSerializer();
            ser.MaxJsonLength = int.MaxValue;
            return ser.Serialize(LockToDict(lk));
        }

        // ---------- xdelta ----------

        /// <summary>Wypakowuje wbudowany xdelta3.exe do wskazanego folderu (folder roboczy obok wyniku – usuwany po zakończeniu; nic nie trafia do %TEMP%).</summary>
        public static string ExtractXdelta(string dir)
        {
            Assembly asm = Assembly.GetExecutingAssembly();
            string exe = System.IO.Path.Combine(dir, "xdelta3.exe");
            using (Stream rs = asm.GetManifestResourceStream("xdelta3.exe"))
            {
                if (rs == null) throw new Exception("Brak wbudowanego xdelta3.exe (program zbudowano bez zasobu).");
                EnsureDir(dir);
                using (FileStream fs = new FileStream(exe, FileMode.Create, FileAccess.Write, FileShare.Read)) rs.CopyTo(fs);
            }
            return exe;
        }

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        static extern bool CreateHardLink(string lpFileName, string lpExistingFileName, IntPtr lpSecurityAttributes);

        /// <summary>Źródło (-s) ze znakami spoza ASCII jest linkowane/kopiowane do folderu ASCII (kompatybilność z xdelta3.exe).</summary>
        string PrepareSource(string file, out bool temporary)
        {
            temporary = false;
            if (IsAscii(file)) return file;
            string dir = null;
            string[] cands = new string[]
            {
                System.IO.Path.Combine(System.IO.Path.GetPathRoot(System.IO.Path.GetFullPath(file)), ".xdp-ascii"),
                System.IO.Path.Combine(Environment.GetEnvironmentVariable("ProgramData") ?? "C:\\ProgramData", "xdp-ascii"),
                System.IO.Path.Combine(System.IO.Path.GetTempPath(), "xdp-ascii")
            };
            foreach (string c in cands)
            {
                if (!IsAscii(c)) continue;
                try { EnsureDir(c); dir = c; break; } catch { }
            }
            if (dir == null) return file; // ostatnia szansa – xdelta 3.3 obsługuje Unicode
            string dst = System.IO.Path.Combine(dir, "src-" + Guid.NewGuid().ToString("N") + ".bin");
            bool linked = false;
            try { linked = CreateHardLink(dst, file, IntPtr.Zero); }
            catch (Exception) { linked = false; } // brak kernel32 (np. test pod Linuksem) – użyjemy kopii
            if (!linked)
            {
                Log("info", "Kopiuję plik źródłowy do ścieżki ASCII: " + System.IO.Path.GetFileName(file));
                File.Copy(file, dst, true);
            }
            temporary = true;
            return dst;
        }

        static readonly Dictionary<string, bool> armorCache = new Dictionary<string, bool>();

        /// <summary>xdelta od 3.3.0 wymaga flagi -a (wyłączenie „armor”, bo dane idą strumieniami); starsze wersje jej nie znają. Brak odpowiedzi = wersja wbudowana (3.3.0).</summary>
        static bool SupportsNoArmor(string xdelta)
        {
            lock (armorCache)
            {
                bool known;
                if (armorCache.TryGetValue(xdelta, out known)) return known;
                bool result = true;
                try
                {
                    ProcessStartInfo psi = new ProcessStartInfo(xdelta, "-V");
                    psi.UseShellExecute = false;
                    psi.CreateNoWindow = true;
                    psi.RedirectStandardOutput = true;
                    psi.RedirectStandardError = true;
                    using (Process p = Process.Start(psi))
                    {
                        string text = p.StandardError.ReadToEnd() + p.StandardOutput.ReadToEnd();
                        p.WaitForExit(5000);
                        Match m = Regex.Match(text, @"ersion\s+(\d+)\.(\d+)");
                        if (m.Success) result = int.Parse(m.Groups[1].Value) * 1000 + int.Parse(m.Groups[2].Value) >= 3003;
                    }
                }
                catch { result = true; }
                armorCache[xdelta] = result;
                return result;
            }
        }

        string Decode(string xdelta, string source, Stream deltaIn, string outTmp, long windowBytes, Action<long> onOut)
        {
            string args = "-d -c -f " + (SupportsNoArmor(xdelta) ? "-a " : "") + "-B " + windowBytes + " -s \"" + source + "\"";
            return RunXdelta(xdelta, args, deltaIn, outTmp, onOut, null);
        }

        /// <summary>Uruchamia xdelta3: wejście ze strumienia na stdin, wynik ze stdout do pliku. Zwraca SHA-256 wyniku.</summary>
        string RunXdelta(string xdelta, string args, Stream deltaIn, string outTmp, Action<long> onOut, Action<long> onIn)
        {
            ProcessStartInfo psi = new ProcessStartInfo(xdelta);
            psi.Arguments = args;
            psi.UseShellExecute = false;
            psi.CreateNoWindow = true;
            psi.RedirectStandardInput = true;
            psi.RedirectStandardOutput = true;
            psi.RedirectStandardError = true;
            using (Process p = Process.Start(psi))
            {
                child = p;
                StringBuilder err = new StringBuilder();
                p.ErrorDataReceived += delegate(object sender, DataReceivedEventArgs ea)
                {
                    if (ea.Data != null) lock (err) { if (err.Length < 4000) err.AppendLine(ea.Data); }
                };
                p.BeginErrorReadLine();
                Thread feeder = new Thread(delegate()
                {
                    try
                    {
                        byte[] buf = new byte[1 << 20];
                        int n;
                        Stream si = p.StandardInput.BaseStream;
                        while ((n = deltaIn.Read(buf, 0, buf.Length)) > 0)
                        {
                            if (Cancelled) break;
                            si.Write(buf, 0, n);
                            if (onIn != null) onIn(n);
                        }
                        si.Flush();
                    }
                    catch { /* xdelta zakończył się wcześniej – błąd zgłosi kod wyjścia */ }
                    finally { try { p.StandardInput.Close(); } catch { } }
                });
                feeder.IsBackground = true;
                feeder.Start();

                string sha;
                using (SHA256 h = SHA256.Create())
                using (FileStream fs = new FileStream(outTmp, FileMode.Create, FileAccess.Write, FileShare.None, 1 << 20))
                {
                    Stream so = p.StandardOutput.BaseStream;
                    byte[] ob = new byte[1 << 20];
                    int r;
                    while ((r = so.Read(ob, 0, ob.Length)) > 0)
                    {
                        if (Cancelled) { try { p.Kill(); } catch { } break; }
                        h.TransformBlock(ob, 0, r, null, 0);
                        fs.Write(ob, 0, r);
                        if (onOut != null) onOut(r);
                    }
                    h.TransformFinalBlock(new byte[0], 0, 0);
                    sha = Hex(h.Hash);
                }
                p.WaitForExit();
                feeder.Join(2000);
                child = null;
                if (Cancelled) { try { File.Delete(outTmp); } catch { } throw new CancelException(); }
                if (p.ExitCode != 0)
                {
                    try { File.Delete(outTmp); } catch { }
                    string msg;
                    lock (err) { msg = err.ToString().Trim().Replace("\r\n", " | ").Replace("\n", " | "); }
                    throw new Exception("xdelta3: " + (msg.Length > 0 ? msg : "kod wyjścia " + p.ExitCode));
                }
                return sha;
            }
        }

        // ---------- stosowanie patcha ----------

        public ApplyCounts Apply(ApplyOptions o, out string destOut, out string backupOut)
        {
            destOut = null;
            backupOut = null;
            if (!File.Exists(o.PatchFile)) throw new Exception("Nie wskazano pliku patcha.");
            PatchManifest m = ReadManifest(o.PatchFile);
            // (1.10.0) plik wykonawczy z opisem oryginału: oryginał jest wymagany i sprawdzany PRZED zastosowaniem patcha
            OriginalLock origLock = ReadLock(o.PatchFile);
            // folder główny jest wymagany tylko dla patcha z deltami albo w trybie „w miejscu” (tam jest folderem docelowym)
            bool needsOrig = NeedsOriginal(m);
            bool haveRoot = !string.IsNullOrEmpty(o.RootDir);
            if (origLock != null && !haveRoot) throw new Exception(NeedsOriginalMessage);
            // (1.9.0) oryginałem może być FOLDER albo POJEDYNCZY PLIK
            if ((needsOrig || o.InPlace || haveRoot || origLock != null) && (!haveRoot || (!Directory.Exists(o.RootDir) && !File.Exists(o.RootDir))))
                throw new Exception(o.InPlace && !needsOrig ? "Nie wskazano (lub nie istnieje) folderu ani pliku docelowego." : "Nie wskazano (lub nie istnieje) folder główny albo plik z oryginałem.");
            rootFileAbs = null;
            if (haveRoot && !Directory.Exists(o.RootDir) && File.Exists(o.RootDir))
            {
                rootFileAbs = System.IO.Path.GetFullPath(o.RootDir);
                o.RootDir = System.IO.Path.GetDirectoryName(rootFileAbs);
                Log("info", "Oryginał: pojedynczy plik " + rootFileAbs);
            }
            if (!haveRoot) o.RootDir = "";
            if (origLock != null)
            {
                Log("info", "Sprawdzam oryginał (" + LockMethodLabel(origLock.Method) + "): " + origLock.Files.Count + " plik(ów) na liście");
                OriginalCheck oc = VerifyOriginal(origLock, o.RootDir, rootFileAbs);
                if (!oc.Ok) throw new Exception(oc.Message);
                Log("success", oc.Message);
            }
            if (!needsOrig) Log("info", "Ten patch " + NeedsText(m));
            string destBase;
            if (!o.InPlace)
            {
                if (string.IsNullOrEmpty(o.OutDir)) throw new Exception("Nie wskazano folderu wyjściowego.");
                if (haveRoot && rootFileAbs == null && string.Equals(System.IO.Path.GetFullPath(o.OutDir).TrimEnd('\\'), System.IO.Path.GetFullPath(o.RootDir).TrimEnd('\\'), StringComparison.OrdinalIgnoreCase))
                    throw new Exception("Folder wyjściowy jest taki sam jak folder główny. Wybierz inny albo użyj trybu „w miejscu”.");
                destBase = o.OutDir;
            }
            else destBase = o.RootDir;

            string xdelta = Environment.GetEnvironmentVariable("XDP_XDELTA3"); // tylko do testów/diagnostyki
            DateTime started = DateTime.Now;
            if (!o.InPlace && o.UseRootFolder && m.RootFolder.Length > 0)
            {
                destBase = SafeJoin(destBase, m.RootFolder);
                Log("info", "Folder główny z patcha: " + m.RootFolder);
            }
            destOut = destBase;
            skipDir = o.InPlace ? null : System.IO.Path.GetFullPath(destBase).TrimEnd('\\', '/');

            List<PlanRow> rows = Plan(m, o.RootDir, rootFileAbs);
            // Struktura folderu zmodyfikowanego (np. romfs/…, exefs/…) – tylko w trybie „nowy folder”.
            // W trybie „w miejscu” pliki trafiają tam, gdzie leży oryginał w folderze głównym.
            bool useLayout = !o.InPlace && o.UseLayout;
            int layoutCount = 0;
            foreach (PlanRow pr in rows)
            {
                bool lay = useLayout && pr.E.OutPath.Length > 0;
                pr.FinalRel = lay ? pr.E.OutPath : pr.OutRel;
                if (lay) layoutCount++;
            }
            if (layoutCount > 0) Log("info", "Struktura folderu zmodyfikowanego z patcha: " + layoutCount + " plik(ów) trafi do ścieżek zgodnych z folderem źródłowym patcha");
            else if (!o.InPlace && o.UseLayout) Log("info", "Patch bez zapisanej struktury (starszy format) – ścieżki wynikowe wg folderu głównego.");
            EnsureDir(destBase);
            string work = System.IO.Path.Combine(destBase, ".xdp-work-" + Guid.NewGuid().ToString("N").Substring(0, 8));
            EnsureDir(work);
            // xdelta3.exe trafia do folderu roboczego w miejscu zapisu wyniku (nie do %TEMP%) i jest usuwany razem z nim
            // xdelta3 jest potrzebny tylko do delt – patch „bez oryginału” obywa się bez niego
            if (needsOrig)
            {
                if (string.IsNullOrEmpty(xdelta)) xdelta = ExtractXdelta(work);
                Log("info", "xdelta3 3.3.0 (" + (xdelta.StartsWith(work, StringComparison.OrdinalIgnoreCase) ? "wbudowany, tymczasowo w folderze roboczym wyniku" : xdelta) + ")");
            }
            string backupRoot = System.IO.Path.Combine(System.IO.Path.Combine(o.RootDir ?? "", "_xdp_backup"), DateTime.Now.ToString("yyyyMMdd-HHmmss"));
            bool backupUsed = false;
            ApplyCounts c = new ApplyCounts();

            double total = 1;
            foreach (PlanRow r in rows) total += (r.E.Type == "delta" ? r.E.SourceSize + r.E.TargetSize : r.E.TargetSize * (r.Root != null ? 2 : 1)) + (o.VerifyWritten ? r.E.TargetSize : 0);
            double done = 0;
            long windowBytes = (long)Math.Max(m.SrcWindowMB, 64) * 1024 * 1024;

            try
            {
                using (ZipArchive zip = OpenPatchZip(o.PatchFile))
                {
                    for (int i = 0; i < rows.Count; i++)
                    {
                        Check();
                        PlanRow r = rows[i];
                        PatchEntry e = r.E;
                        string tmp = System.IO.Path.Combine(work, "o-" + i + ".tmp");
                        string label = (i + 1) + "/" + rows.Count + "  " + e.Path;
                        try
                        {
                            if (r.Status == "missing")
                            {
                                c.Missing++;
                                Log("warn", "✗ brak pliku źródłowego: " + e.Path);
                                done += e.SourceSize + e.TargetSize;
                                continue;
                            }

                            if (e.Type == "add" && r.Root != null)
                            {
                                // plik „bez zmian” – jeśli w folderze głównym jest identyczny, nic nie trzeba zapisywać
                                string same = HashFile(r.Root.Abs, null);
                                done += e.TargetSize;
                                if (same == e.TargetSha)
                                {
                                    c.Already++;
                                    Log("info", "= bez zmian: " + r.FinalRel);
                                    if (!o.InPlace) CopyUnlessSame(r.Root.Abs, SafeJoin(destBase, r.FinalRel));
                                    continue;
                                }
                                Log("warn", "! plik w folderze głównym różni się od wersji z patcha – zostanie zastąpiony: " + r.FinalRel);
                            }

                            if (e.Type == "add")
                            {
                                Report(done / total, label, false);
                                ZipArchiveEntry ze = zip.GetEntry(e.Entry);
                                if (ze == null) throw new Exception("Brak wpisu \"" + e.Entry + "\" w patchu (uszkodzony plik?)");
                                Dictionary<string, string> gotAdd;
                                MultiHasher hAdd = new MultiHasher(AlgosOf(e.TargetHashes));
                                using (Stream zs = ze.Open())
                                using (FileStream fs = new FileStream(tmp, FileMode.Create, FileAccess.Write, FileShare.None, 1 << 20))
                                {
                                    byte[] buf = new byte[1 << 20];
                                    int n;
                                    while ((n = zs.Read(buf, 0, buf.Length)) > 0)
                                    {
                                        Check();
                                        hAdd.Update(buf, 0, n);
                                        fs.Write(buf, 0, n);
                                        done += n;
                                        Report(done / total, label, false);
                                    }
                                    gotAdd = hAdd.Final();
                                }
                                List<string> badAdd = MultiHasher.Diff(WantOf(e.TargetHashes, e.TargetSha), gotAdd);
                                if (badAdd.Count > 0) throw new Exception("Suma kontrolna pliku się nie zgadza (" + AlgoNames(badAdd) + ") – patch uszkodzony?");
                                string destAdd = FinishFile(tmp, r.FinalRel, destBase, o, backupRoot, ref backupUsed);
                                if (o.VerifyWritten) { VerifyDisk(destAdd, e, label, ref done, total, backupUsed); c.Verified++; }
                                c.Added++;
                                Log("info", "+ " + r.FinalRel);
                                continue;
                            }

                            // delta
                            Report(done / total, "Weryfikacja: " + label, false);
                            long seen = 0;
                            Dictionary<string, string> srcH = HashFileMulti(r.Root.Abs, AlgosOf(e.SourceHashes), delegate(long n2)
                            {
                                done += n2;
                                seen += n2;
                                Report(done / total, "Weryfikacja: " + label, false);
                            });
                            string srcSha = srcH["sha256"];
                            done += Math.Max(0, e.SourceSize - seen);
                            List<string> srcBad = srcSha == e.SourceSha ? MultiHasher.Diff(WantOf(e.SourceHashes, e.SourceSha), srcH) : new List<string>(new string[] { "sha256" });
                            if (srcSha == e.TargetSha)
                            {
                                c.Already++;
                                Log("info", "✓ już załatany: " + r.FinalRel);
                                if (!o.InPlace) CopyUnlessSame(r.Root.Abs, SafeJoin(destBase, r.FinalRel));
                                done += e.TargetSize;
                                continue;
                            }
                            if (srcBad.Count > 0 && !o.Force)
                            {
                                c.Mismatch++;
                                Log("warn", "✗ zła wersja pliku źródłowego (niezgodne sumy: " + AlgoNames(srcBad) + "): " + r.Root.Rel);
                                done += e.TargetSize;
                                continue;
                            }
                            if (srcBad.Count > 0) Log("warn", "! wymuszono patchowanie mimo niezgodnej sumy: " + r.Root.Rel);

                            ZipArchiveEntry de = zip.GetEntry(e.Entry);
                            if (de == null) throw new Exception("Brak wpisu \"" + e.Entry + "\" w patchu (uszkodzony plik?)");
                            bool temp;
                            string src = PrepareSource(r.Root.Abs, out temp);
                            string outSha;
                            try
                            {
                                using (Stream ds = de.Open())
                                {
                                    outSha = Decode(xdelta, src, ds, tmp, windowBytes, delegate(long n3)
                                    {
                                        done += n3;
                                        Report(done / total, "Stosowanie delty: " + label, false);
                                    });
                                }
                            }
                            finally
                            {
                                if (temp) { try { File.Delete(src); } catch { } }
                            }
                            if (outSha != e.TargetSha)
                            {
                                try { File.Delete(tmp); } catch { }
                                throw new Exception("Weryfikacja wyniku nie powiodła się (SHA-256 różni się od oczekiwanego)");
                            }
                            string destP = FinishFile(tmp, r.FinalRel, destBase, o, backupRoot, ref backupUsed);
                            if (o.VerifyWritten) { VerifyDisk(destP, e, label, ref done, total, backupUsed); c.Verified++; }
                            c.Patched++;
                            Log("info", "✓ " + r.FinalRel);
                        }
                        catch (CancelException) { throw; }
                        catch (Exception ex)
                        {
                            c.Failed++;
                            Log("error", "Błąd przy \"" + e.Path + "\": " + ex.Message);
                            try { if (File.Exists(tmp)) File.Delete(tmp); } catch { }
                        }
                    }
                }
                Report(1, "Gotowe", true);
                if (backupUsed) backupOut = backupRoot;
                Log(c.Failed == 0 ? "success" : "warn", string.Format(
                    "Zakończono w {0:0.0} s: załatane {1}, nowe {2}, już załatane {3}, brak {4}, zła wersja {5}, błędy {6}",
                    (DateTime.Now - started).TotalSeconds, c.Patched, c.Added, c.Already, c.Missing, c.Mismatch, c.Failed));
                if (o.VerifyWritten) Log("info", "Zweryfikowano po zapisie (sumy z patcha: " + AlgoNames(m.Algos) + "): " + c.Verified + " plik(ów)");
                return c;
            }
            finally
            {
                try { Directory.Delete(work, true); } catch { }
            }
        }

        /// <summary>(1.9.0) Czy ścieżka wskazuje dokładnie ten plik, który jest oryginałem (tryb „nowy folder” w folderze pliku).</summary>
        bool IsRootFile(string dest)
        {
            return rootFileAbs != null && string.Equals(System.IO.Path.GetFullPath(dest), rootFileAbs, StringComparison.OrdinalIgnoreCase);
        }

        void CopyUnlessSame(string src, string dest)
        {
            if (IsRootFile(dest) || string.Equals(System.IO.Path.GetFullPath(src), System.IO.Path.GetFullPath(dest), StringComparison.OrdinalIgnoreCase)) return;
            EnsureDir(System.IO.Path.GetDirectoryName(dest));
            File.Copy(src, dest, true);
        }

        string FinishFile(string tmp, string outRel, string destBase, ApplyOptions o, string backupRoot, ref bool backupUsed)
        {
            string dest = SafeJoin(destBase, outRel);
            if (!o.InPlace && IsRootFile(dest))
                throw new Exception("Plik wynikowy nadpisałby wskazany oryginał – wybierz inny folder wyjściowy albo tryb „w miejscu”.");
            if (o.InPlace && File.Exists(dest))
            {
                if (o.Backup)
                {
                    string bpath = SafeJoin(backupRoot, outRel);
                    MoveFile(dest, bpath);
                    backupUsed = true;
                    try { MoveFile(tmp, dest); }
                    catch
                    {
                        try { MoveFile(bpath, dest); } catch { }
                        throw;
                    }
                    return dest;
                }
                File.Delete(dest);
            }
            MoveFile(tmp, dest);
            return dest;
        }

        /// <summary>Po zapisie wczytuje plik z dysku i porównuje WSZYSTKIE sumy z patcha (SHA-256 + CRC-32/MD5/SHA-1, jeśli są).</summary>
        void VerifyDisk(string dest, PatchEntry e, string label, ref double done, double total, bool backupUsed)
        {
            double d0 = done;
            long seen = 0;
            Dictionary<string, string> h = HashFileMulti(dest, AlgosOf(e.TargetHashes), delegate(long n)
            {
                seen += n;
                Report((d0 + seen) / total, "Weryfikacja zapisanego pliku: " + label, false);
            });
            done = d0 + e.TargetSize;
            List<string> bad = MultiHasher.Diff(WantOf(e.TargetHashes, e.TargetSha), h);
            if (bad.Count > 0)
                throw new Exception("Weryfikacja zapisanego pliku nie powiodła się (niezgodne sumy: " + AlgoNames(bad) + ")" + (backupUsed ? " – oryginał jest w kopii zapasowej" : ""));
        }

        // ---------- integralność patcha i sumy plików ----------

        /// <summary>
        /// Sprawdza patch BEZ oryginałów: SHA-256 każdego wpisu (delta – entrySha256, nowy plik – targetSha256) oraz rozmiar wpisu.
        /// Zwraca liczbę uszkodzonych wpisów; legacy = wpisy delta ze starszego patcha (bez sumy wpisu – sprawdzono tylko rozmiar).
        /// </summary>
        public int VerifyPatch(string patchFile, out int checkedCount, out int legacy)
        {
            PatchManifest m = ReadManifest(patchFile);
            int bad = 0;
            legacy = 0;
            checkedCount = 0;
            double total = 1;
            foreach (PatchEntry e0 in m.Files) total += e0.PatchSize;
            double done = 0;
            using (ZipArchive zip = OpenPatchZip(patchFile))
            {
                foreach (PatchEntry e in m.Files)
                {
                    Check();
                    checkedCount++;
                    ZipArchiveEntry ze = zip.GetEntry(e.Entry);
                    if (ze == null) { bad++; Log("error", "✗ " + e.Path + ": brak wpisu w archiwum patcha"); continue; }
                    string want = e.Type == "delta" ? e.EntrySha : e.TargetSha;
                    MultiHasher h = new MultiHasher(new string[] { "sha256" });
                    long seen = 0;
                    try
                    {
                        using (Stream zs = ze.Open())
                        {
                            byte[] buf = new byte[1 << 20];
                            int n;
                            while ((n = zs.Read(buf, 0, buf.Length)) > 0)
                            {
                                Check();
                                h.Update(buf, 0, n);
                                seen += n;
                                done += n;
                                Report(done / total, "Sprawdzanie integralności: " + e.Path, false);
                            }
                        }
                    }
                    catch (InvalidDataException ex) { bad++; Log("error", "✗ " + e.Path + ": uszkodzony wpis (" + ex.Message + ")"); continue; }
                    string got = h.Final()["sha256"];
                    if (e.PatchSize > 0 && seen != e.PatchSize) { bad++; Log("error", "✗ " + e.Path + ": rozmiar wpisu " + seen + " ≠ " + e.PatchSize); continue; }
                    if (want.Length == 0) { legacy++; continue; }
                    if (!string.Equals(got, want, StringComparison.OrdinalIgnoreCase)) { bad++; Log("error", "✗ " + e.Path + ": SHA-256 wpisu nie zgadza się z manifestem"); }
                }
            }
            Report(1, "Gotowe", true);
            Log(bad == 0 ? "success" : "error", bad == 0 ? "Patch jest nienaruszony (" + checkedCount + " wpisów sprawdzono)" : "Patch jest USZKODZONY: " + bad + " z " + checkedCount + " wpisów nie przeszło kontroli");
            if (legacy > 0) Log("info", legacy + " wpisów delta ze starszego patcha – sprawdzono tylko rozmiar (brak sumy wpisu).");
            return bad;
        }

        /// <summary>Sumy kontrolne pliku w jednym przebiegu (do porównania z sumą podaną przez autora).</summary>
        public Dictionary<string, string> FileHashes(string file, IEnumerable<string> algos, Action<long> onBytes)
        {
            return HashFileMulti(file, algos, onBytes);
        }

        /// <summary>Sumy fragmentu pliku [start, start+len) – np. patch wbudowany w .exe.</summary>
        public Dictionary<string, string> RangeHashes(string file, long start, long len, IEnumerable<string> algos)
        {
            MultiHasher h = new MultiHasher(algos);
            using (FileStream fs = new FileStream(file, FileMode.Open, FileAccess.Read, FileShare.ReadWrite, 1 << 20))
            {
                fs.Seek(start, SeekOrigin.Begin);
                byte[] buf = new byte[1 << 20];
                long left = len;
                while (left > 0)
                {
                    int n = fs.Read(buf, 0, (int)Math.Min((long)buf.Length, left));
                    if (n <= 0) break;
                    Check();
                    h.Update(buf, 0, n);
                    left -= n;
                }
            }
            return h.Final();
        }

#if !APPLY_ONLY
        // ---------- budowanie patcha (tylko wariant „budowa + stosowanie”) ----------

        public class BuildRow
        {
            public string Rel, Abs, Status = "new", OrigRel, OrigAbs, StorePath = "";
            public long Size, OrigSize;
        }

        public class BuildAnalysis
        {
            public bool Pair, Standalone;
            public int ModCount, OrigCount;
            public List<BuildRow> Rows = new List<BuildRow>();
        }

        /// <summary>(1.11.0) Normalizuje nazwę kompresji wtórnej xdelta (zgodnie z pełną wersją: default, none, lzma, djw, fgk).</summary>
        public static string NormSecondary(string s)
        {
            if (s == null) return "default";
            s = s.Trim().ToLowerInvariant();
            return (s == "none" || s == "lzma" || s == "djw" || s == "fgk") ? s : "default";
        }

        /// <summary>Argument dla xdelta3 -S (pusty = ustawienie domyślne xdelta3).</summary>
        static string SecondaryArg(string s)
        {
            s = NormSecondary(s);
            return s == "default" ? "" : s;
        }

        public class BuildOptions
        {
            public string ModPath, OrigPath, OutFile, Name = "", Description = "";
            public int Level = 6, SrcWindowMB = 64;
            public string Secondary = "default"; // 1.11.0: kompresja wtórna xdelta (-S): "default" | "lzma" | "djw" | "fgk" | "none" – jak w pełnej wersji
            public bool IncludeIdentical, IncludeRootFolder, KeepLayout = true, MakeExe, WriteChecksumFile = true;
            public bool MakeLocked; // 1.10.0: 3. rodzaj patcha „oryginał inny + zmodyfikowane pliki” – tylko .xdp: pełne kopie + opis DOWOLNEGO oryginału w manifeście (bez zgodnego oryginału patch się nie uruchomi)
            public string LockMethod = "sha256"; // "sha256" (suma kontrolna każdego pliku) albo "size" (sam rozmiar – szybko)
            public bool Standalone; // patch tylko ze zmodyfikowanych plików: bez oryginału, każdy plik w całości (deflate)
            public List<string> Extra = new List<string>(new string[] { "crc32", "md5", "sha1" }); // dodatkowe sumy obok SHA-256
        }

        public class BuildResult
        {
            public bool Pair, Standalone;
            public string OutFile, ExeFile, ExeError, ChecksumFile;
            public bool Locked; // 1.10.0: patch zawiera opis oryginału (3. rodzaj) – bez zgodnego oryginału się nie uruchomi
            public int LockCount; // liczba plików oryginału w opisie
            public string LockMethod = "sha256";
            public long PatchSize;
            public int Delta, Added, Identical, IdenticalIncluded;
            public Dictionary<string, string> PatchHashes, ExeHashes;
        }

        /// <summary>Analiza: dwa foldery (dopasowanie po strukturze) albo dwa pojedyncze pliki dowolnego typu (para plików).</summary>
        public BuildAnalysis AnalyzeBuild(string mod, string orig)
        {
            if (string.IsNullOrEmpty(mod)) throw new Exception("Nie wskazano zmodyfikowanych plików.");
            if (string.IsNullOrEmpty(orig)) throw new Exception("Nie wskazano oryginału.");
            bool mf = File.Exists(mod), md = Directory.Exists(mod), of = File.Exists(orig), od = Directory.Exists(orig);
            if (!mf && !md) throw new Exception("Nie istnieje: zmodyfikowane pliki (" + mod + ")");
            if (!of && !od) throw new Exception("Nie istnieje: oryginał (" + orig + ")");
            if (mf != of) throw new Exception("Wskaż albo dwa foldery, albo dwa pliki (tryb pary plików) – nie można mieszać pliku z folderem.");
            if (string.Equals(System.IO.Path.GetFullPath(mod).TrimEnd('\\', '/'), System.IO.Path.GetFullPath(orig).TrimEnd('\\', '/'), StringComparison.OrdinalIgnoreCase))
                throw new Exception("Zmodyfikowany i oryginalny element to ta sama ścieżka.");
            BuildAnalysis a = new BuildAnalysis();
            skipDir = null;
            if (mf)
            {
                FileInfo m = new FileInfo(mod), o = new FileInfo(orig);
                BuildRow r = new BuildRow();
                r.Rel = m.Name; r.Abs = m.FullName; r.Size = m.Length;
                r.Status = "exact"; r.OrigRel = o.Name; r.OrigAbs = o.FullName; r.OrigSize = o.Length; r.StorePath = o.Name;
                a.Pair = true; a.ModCount = a.OrigCount = 1;
                a.Rows.Add(r);
                return a;
            }
            Report(0, "Skanowanie folderu ze zmodyfikowanymi plikami…", true);
            List<FileRec> mods = Walk(mod);
            Report(0, "Skanowanie folderu oryginalnego…", true);
            List<FileRec> origs = Walk(orig);
            a.ModCount = mods.Count;
            a.OrigCount = origs.Count;
            List<PatchEntry> items = new List<PatchEntry>();
            Dictionary<PatchEntry, FileRec> itemOf = new Dictionary<PatchEntry, FileRec>();
            foreach (FileRec f in mods)
            {
                PatchEntry pe = new PatchEntry();
                pe.Path = f.Rel;
                items.Add(pe);
                itemOf[pe] = f;
            }
            MatchOutcome mo = MatchEntries(items, origs);
            foreach (PatchEntry pe in items)
            {
                FileRec f = itemOf[pe];
                Found fd = mo.Found[pe];
                BuildRow r = new BuildRow();
                r.Rel = f.Rel; r.Abs = f.Abs; r.Size = f.Size;
                if (fd.Cands.Count == 0 || fd.Common == 0)
                {
                    r.Status = "new";
                    r.StorePath = MapPath(f.Rel, mo.OffFrom, mo.OffTo, mo.HasOffset);
                }
                else
                {
                    string st;
                    FileRec pick = PickCandidate(fd, mo.Votes, out st);
                    r.Status = st; r.OrigRel = pick.Rel; r.OrigAbs = pick.Abs; r.OrigSize = pick.Size; r.StorePath = pick.Rel;
                }
                a.Rows.Add(r);
            }
            return a;
        }

        /// <summary>Tryb „bez oryginału”: tylko folder (albo plik) ze zmodyfikowanymi plikami – wszystkie wiersze to „new”, ścieżka w patchu = ścieżka względna.</summary>
        public BuildAnalysis AnalyzeStandalone(string mod)
        {
            if (string.IsNullOrEmpty(mod)) throw new Exception("Nie wskazano zmodyfikowanych plików.");
            bool mf = File.Exists(mod), md = Directory.Exists(mod);
            if (!mf && !md) throw new Exception("Nie istnieje: zmodyfikowane pliki (" + mod + ")");
            BuildAnalysis a = new BuildAnalysis();
            a.Standalone = true;
            skipDir = null;
            if (mf)
            {
                FileInfo m = new FileInfo(mod);
                BuildRow r = new BuildRow();
                r.Rel = m.Name; r.Abs = m.FullName; r.Size = m.Length; r.Status = "new"; r.StorePath = m.Name;
                a.ModCount = 1;
                a.Rows.Add(r);
                return a;
            }
            Report(0, "Skanowanie folderu ze zmodyfikowanymi plikami…", true);
            List<FileRec> mods = Walk(mod);
            a.ModCount = mods.Count;
            foreach (FileRec f in mods)
            {
                BuildRow r = new BuildRow();
                r.Rel = f.Rel; r.Abs = f.Abs; r.Size = f.Size; r.Status = "new"; r.StorePath = f.Rel;
                a.Rows.Add(r);
            }
            return a;
        }

        static Dictionary<string, object> Extras(Dictionary<string, string> h)
        {
            Dictionary<string, object> d = new Dictionary<string, object>();
            foreach (KeyValuePair<string, string> kv in h) if (kv.Key != "sha256") d[kv.Key] = kv.Value;
            return d.Count > 0 ? d : null;
        }

        /// <summary>
        /// (1.10.0) Opis DOWOLNEGO oryginału (folder ze strukturą albo pojedynczy plik): ścieżki względne, rozmiary i – przy metodzie „sha256” – sumy SHA-256.
        /// Odpowiednik electron/core/lock.cjs → scan. `excludeFile` = tworzony właśnie patch (jeśli leży w skanowanym folderze).
        /// </summary>
        OriginalLock ScanOriginal(string origPath, string method, string excludeFile)
        {
            OriginalLock lk = new OriginalLock();
            lk.Method = method == "size" ? "size" : "sha256";
            List<FileRec> files = new List<FileRec>();
            if (File.Exists(origPath))
            {
                FileInfo fi = new FileInfo(origPath);
                FileRec fr = new FileRec();
                fr.Rel = fi.Name; fr.Abs = fi.FullName; fr.Size = fi.Length;
                fr.Parts = new string[] { fi.Name };
                fr.LParts = new string[] { fi.Name.ToLowerInvariant() };
                files.Add(fr);
                lk.RootType = "file";
                lk.RootName = fi.Name;
            }
            else
            {
                Report(0, "Skanowanie oryginału…", true);
                skipDir = null;
                files = Walk(origPath);
                lk.RootType = "folder";
                lk.RootName = System.IO.Path.GetFileName(System.IO.Path.GetFullPath(origPath).TrimEnd('\\', '/'));
            }
            double total = 1, done = 0;
            foreach (FileRec f0 in files) total += f0.Size;
            foreach (FileRec f in files)
            {
                Check();
                if (string.Equals(System.IO.Path.GetFullPath(f.Abs), excludeFile, StringComparison.OrdinalIgnoreCase)) continue;
                LockFile lf = new LockFile();
                lf.Path = f.Rel;
                lf.Size = f.Size;
                if (lk.Method == "sha256")
                {
                    string rel = f.Rel;
                    lf.Sha256 = HashFile(f.Abs, delegate(long n) { done += n; Report(done / total, "Sumy kontrolne oryginału: " + rel, false); });
                }
                lk.Files.Add(lf);
            }
            if (lk.Files.Count == 0) throw new Exception("Wskazany oryginał nie zawiera żadnych plików – nie ma czego porównywać.");
            return lk;
        }

        /// <summary>Buduje patch .xdp (ZIP: manifest.json v4 + d/*.xdelta + a/*.bin) i – opcjonalnie – samodzielny .exe oraz plik .sha256.</summary>
        public BuildResult Build(BuildOptions o)
        {
            if (string.IsNullOrEmpty(o.OutFile)) throw new Exception("Nie wskazano pliku wyjściowego patcha.");
            DateTime started = DateTime.Now;
            string outFull = System.IO.Path.GetFullPath(o.OutFile);
            bool lockMode = o.MakeLocked;
            string secUsed = NormSecondary(o.Secondary); // kompresja wtórna faktycznie użyta (przy fallbacku „default”)
            if (lockMode && (string.IsNullOrEmpty(o.OrigPath) || (!File.Exists(o.OrigPath) && !Directory.Exists(o.OrigPath))))
                throw new Exception("Wskaż oryginał (dowolny plik albo folder) – patch „oryginał inny + zmodyfikowane pliki” uruchomi się tylko z nim.");
            // 3. rodzaj patcha nie liczy delt: zmodyfikowane pliki idą w całości, a oryginał jest tylko „kluczem”
            BuildAnalysis a = (o.Standalone || lockMode) ? AnalyzeStandalone(o.ModPath) : AnalyzeBuild(o.ModPath, o.OrigPath);
            List<BuildRow> rows = new List<BuildRow>();
            foreach (BuildRow r in a.Rows)
                if (!string.Equals(System.IO.Path.GetFullPath(r.Abs), outFull, StringComparison.OrdinalIgnoreCase)) rows.Add(r);
            if (rows.Count == 0) throw new Exception("Brak plików do spakowania w patchu.");
            Log("info", "Plików do przetworzenia: " + rows.Count + (a.Standalone ? " (tryb bez oryginału – pełne kopie plików)" : a.Pair ? " (para plików)" : " (w oryginale: " + a.OrigCount + ")"));

            List<string> algos = new List<string>();
            algos.Add("sha256");
            foreach (string x in o.Extra) if (x != "sha256" && Array.IndexOf(MultiHasher.All, x) >= 0 && !algos.Contains(x)) algos.Add(x);

            string outDir = System.IO.Path.GetDirectoryName(outFull);
            EnsureDir(outDir);
            string work = System.IO.Path.Combine(outDir, ".xdp-work-" + Guid.NewGuid().ToString("N").Substring(0, 8));
            EnsureDir(work);
            string xdelta = Environment.GetEnvironmentVariable("XDP_XDELTA3");
            List<Dictionary<string, object>> files = new List<Dictionary<string, object>>();
            List<string[]> items = new List<string[]>(); // plik, nazwa wpisu w ZIP
            OriginalLock lockInfo = null; // 1.10.0: opis oryginału (tylko 3. rodzaj patcha) – skanowany po przetworzeniu plików
            BuildResult res = new BuildResult();
            res.Pair = a.Pair;
            res.Standalone = a.Standalone;
            res.OutFile = outFull;
            int failures = 0;
            double total = 1, done = 0;
            foreach (BuildRow r in rows) total += r.OrigSize + r.Size * 2;
            long windowBytes = (long)Math.Max(o.SrcWindowMB, 64) * 1024 * 1024;
            try
            {
                for (int i = 0; i < rows.Count; i++)
                {
                    Check();
                    BuildRow r = rows[i];
                    string id = (i + 1).ToString("000000");
                    string label = (i + 1) + "/" + rows.Count + "  " + r.Rel;
                    Dictionary<string, object> f = new Dictionary<string, object>();
                    f["id"] = i + 1;
                    f["path"] = r.StorePath;
                    if (o.KeepLayout || a.Standalone) f["outPath"] = r.Rel;
                    try
                    {
                        if (r.Status == "new" || r.OrigSize == 0)
                        {
                            Dictionary<string, string> hh = HashFileMulti(r.Abs, algos, delegate(long n) { done += n; Report(done / total, "Hashowanie nowego pliku: " + label, false); });
                            done += r.Size + r.OrigSize;
                            f["type"] = "add";
                            f["entry"] = "a/" + id + ".bin";
                            f["targetSize"] = r.Size;
                            f["targetSha256"] = hh["sha256"];
                            Dictionary<string, object> ex = Extras(hh);
                            if (ex != null) f["targetHashes"] = ex;
                            f["patchSize"] = r.Size;
                            items.Add(new string[] { r.Abs, "a/" + id + ".bin" });
                            files.Add(f);
                            res.Added++;
                            Log("info", "+ nowy plik: " + r.StorePath);
                            continue;
                        }
                        Dictionary<string, string> srcH = HashFileMulti(r.OrigAbs, algos, delegate(long n) { done += n; Report(done / total, "Hashowanie oryginału: " + label, false); });
                        Dictionary<string, string> tgtH = HashFileMulti(r.Abs, algos, delegate(long n) { done += n; Report(done / total, "Hashowanie pliku zmodyfikowanego: " + label, false); });
                        if (srcH["sha256"] == tgtH["sha256"])
                        {
                            res.Identical++;
                            done += r.Size;
                            if (o.IncludeIdentical)
                            {
                                f["type"] = "add";
                                f["identical"] = true;
                                f["entry"] = "a/" + id + ".bin";
                                f["sourceSha256"] = srcH["sha256"];
                                Dictionary<string, object> exs = Extras(srcH);
                                if (exs != null) f["sourceHashes"] = exs;
                                f["targetSize"] = r.Size;
                                f["targetSha256"] = tgtH["sha256"];
                                Dictionary<string, object> ext = Extras(tgtH);
                                if (ext != null) f["targetHashes"] = ext;
                                f["patchSize"] = r.Size;
                                items.Add(new string[] { r.Abs, "a/" + id + ".bin" });
                                files.Add(f);
                                res.IdenticalIncluded++;
                                Log("info", "= bez zmian (dołączono do patcha): " + r.Rel);
                            }
                            else Log("info", "= bez zmian (pominięto): " + r.Rel);
                            continue;
                        }
                        if (string.IsNullOrEmpty(xdelta)) xdelta = ExtractXdelta(work);
                        string deltaFile = System.IO.Path.Combine(work, "d-" + id + ".xdelta");
                        bool temp;
                        string src = PrepareSource(r.OrigAbs, out temp);
                        try
                        {
                            // 1.11.0: poziom kompresji (-0..-9) i kompresja wtórna (-S) jak w pełnej wersji; gdy dany xdelta3 nie zna wybranej
                            // kompresji wtórnej (np. brak LZMA), delta jest liczona ponownie z ustawieniem domyślnym – patch zawsze powstaje.
                            string baseArgs = "-e -c -f " + (SupportsNoArmor(xdelta) ? "-a " : "") + "-" + Math.Max(0, Math.Min(9, o.Level)) + " -B " + windowBytes;
                            string secArg = SecondaryArg(secUsed);
                            double doneBefore = done;
                            while (true)
                            {
                                string args = baseArgs + (secArg.Length > 0 ? " -S " + secArg : "") + " -s \"" + src + "\"";
                                try
                                {
                                    using (FileStream input = new FileStream(r.Abs, FileMode.Open, FileAccess.Read, FileShare.ReadWrite, 1 << 20))
                                        RunXdelta(xdelta, args, input, deltaFile, null, delegate(long n) { done += n; Report(done / total, "Tworzenie delty (xdelta3): " + label, false); });
                                    break;
                                }
                                catch (CancelException) { throw; }
                                catch (Exception ex)
                                {
                                    if (secArg.Length == 0) throw;
                                    Log("warn", "xdelta3 nie przyjął kompresji wtórnej „" + secArg + "” (" + ex.Message + ") – ponawiam z ustawieniem domyślnym.");
                                    secArg = ""; secUsed = "default"; done = doneBefore;
                                }
                            }
                        }
                        finally
                        {
                            if (temp) { try { File.Delete(src); } catch { } }
                        }
                        long dsz = new FileInfo(deltaFile).Length;
                        f["type"] = "delta";
                        f["entry"] = "d/" + id + ".xdelta";
                        f["sourceSize"] = r.OrigSize;
                        f["sourceSha256"] = srcH["sha256"];
                        Dictionary<string, object> exS = Extras(srcH);
                        if (exS != null) f["sourceHashes"] = exS;
                        f["targetSize"] = r.Size;
                        f["targetSha256"] = tgtH["sha256"];
                        Dictionary<string, object> exT = Extras(tgtH);
                        if (exT != null) f["targetHashes"] = exT;
                        f["patchSize"] = dsz;
                        f["entrySha256"] = HashFileMulti(deltaFile, new string[] { "sha256" }, null)["sha256"];
                        items.Add(new string[] { deltaFile, "d/" + id + ".xdelta" });
                        files.Add(f);
                        res.Delta++;
                        Log("info", "Δ " + r.StorePath + "  (" + dsz + " B, " + (r.Size > 0 ? Math.Round(dsz * 1000.0 / r.Size) / 10.0 : 0) + "% rozmiaru pliku)");
                    }
                    catch (CancelException) { throw; }
                    catch (Exception ex)
                    {
                        failures++;
                        Log("error", "Błąd przy \"" + r.Rel + "\": " + ex.Message);
                    }
                }
                if (failures > 0) throw new Exception("Nie udało się przetworzyć " + failures + " plik(ów) – patch nie został zapisany. Szczegóły w dzienniku.");
                if (items.Count == 0) throw new Exception("Wszystkie pliki są identyczne z oryginałem – nie ma czego patchować. Włącz opcję „Dołącz pliki bez zmian”, aby mimo to je spakować.");

                if (lockMode)
                {
                    Log("info", "Oryginał-klucz: " + o.OrigPath + " (porównanie: " + LockMethodLabel(o.LockMethod == "size" ? "size" : "sha256") + ")");
                    lockInfo = ScanOriginal(o.OrigPath, o.LockMethod, outFull);
                    Log("info", "Oryginał-klucz: " + lockInfo.Files.Count + " plik(ów) w opisie (" + (lockInfo.RootType == "file" ? "pojedynczy plik" : "folder") + ")");
                }
                files.Sort(delegate(Dictionary<string, object> p, Dictionary<string, object> q) { return string.CompareOrdinal((string)p["path"], (string)q["path"]); });
                Dictionary<string, object> man = new Dictionary<string, object>();
                man["format"] = "xdelta-folder-patch";
                man["version"] = lockMode ? 5 : 4; // v5 tylko z opisem oryginału – starsze programy odrzucą taki patch zamiast zignorować „klucz”
                man["name"] = o.Name.Length > 0 ? o.Name : System.IO.Path.GetFileNameWithoutExtension(outFull);
                man["description"] = o.Description ?? "";
                man["createdAt"] = DateTime.UtcNow.ToString("yyyy-MM-dd'T'HH:mm:ss.fff'Z'");
                man["createdWith"] = "XDelta Patcher Lite " + Assembly.GetExecutingAssembly().GetName().Version.ToString(3);
                man["xdelta"] = "3.3.0";
                if (o.IncludeRootFolder && !a.Pair)
                {
                    string rf = SafeRootFolder(System.IO.Path.GetFileName(System.IO.Path.GetFullPath(o.ModPath).TrimEnd('\\', '/')));
                    if (rf.Length > 0) man["rootFolder"] = rf;
                }
                Dictionary<string, object> mo = new Dictionary<string, object>();
                mo["level"] = o.Level; mo["secondary"] = secUsed; mo["checksum"] = true; mo["srcWindowMB"] = o.SrcWindowMB;
                man["options"] = mo;
                Dictionary<string, object> ck = new Dictionary<string, object>();
                ck["algorithms"] = algos.ToArray();
                ck["entryHashes"] = true;
                man["checksums"] = ck;
                man["pair"] = a.Pair;
                man["standalone"] = a.Standalone && !lockMode;
                man["requiresOriginal"] = res.Delta > 0 || lockMode;
                if (lockMode) man["lock"] = LockToDict(lockInfo);
                man["files"] = files.ToArray();
                JavaScriptSerializer ser = new JavaScriptSerializer();
                ser.MaxJsonLength = int.MaxValue;
                string json = ser.Serialize(man);

                Report(done / total, "Zapisywanie pliku patcha…", true);
                string tmpOut = outFull + ".tmp";
                try
                {
                    using (FileStream fso = new FileStream(tmpOut, FileMode.Create, FileAccess.Write, FileShare.None, 1 << 20))
                    using (ZipArchive zip = new ZipArchive(fso, ZipArchiveMode.Create))
                    {
                        ZipArchiveEntry me = zip.CreateEntry("manifest.json", CompressionLevel.Optimal);
                        using (StreamWriter sw = new StreamWriter(me.Open(), new UTF8Encoding(false))) sw.Write(json);
                        foreach (string[] it in items)
                        {
                            // 1.11.0: pełne kopie plików (wpisy a/…) są kompresowane deflate (chyba że wybrano „Brak kompresji”); delty xdelta (d/…) są już skompresowane
                            ZipArchiveEntry ze = zip.CreateEntry(it[1], (it[1].StartsWith("a/") && o.Level > 0) ? CompressionLevel.Optimal : CompressionLevel.NoCompression);
                            using (Stream zs = ze.Open())
                            using (FileStream src2 = new FileStream(it[0], FileMode.Open, FileAccess.Read, FileShare.ReadWrite, 1 << 20))
                            {
                                byte[] buf = new byte[1 << 20];
                                int n;
                                while ((n = src2.Read(buf, 0, buf.Length)) > 0) { Check(); zs.Write(buf, 0, n); }
                            }
                        }
                    }
                    if (File.Exists(outFull)) File.Delete(outFull);
                    File.Move(tmpOut, outFull);
                }
                catch
                {
                    try { if (File.Exists(tmpOut)) File.Delete(tmpOut); } catch { }
                    throw;
                }
                res.PatchSize = new FileInfo(outFull).Length;
                Log("success", "Patch zapisany: " + outFull + " (" + res.PatchSize + " B)");

                if (lockMode)
                {
                    // 3. rodzaj patcha tworzy WYŁĄCZNIE plik .xdp (bez .exe) – opis oryginału jest w manifeście
                    res.Locked = true;
                    res.LockCount = lockInfo.Files.Count;
                    res.LockMethod = lockInfo.Method;
                }
                else if (o.MakeExe)
                {
                    try
                    {
                        res.ExeFile = System.IO.Path.Combine(outDir, System.IO.Path.GetFileNameWithoutExtension(outFull) + ".exe");
                        MakeSelfExtractor(outFull, res.ExeFile);
                        Log("success", "Samodzielny patcher: " + res.ExeFile + " (" + new FileInfo(res.ExeFile).Length + " B)");
                    }
                    catch (Exception ex)
                    {
                        res.ExeError = ex.Message;
                        res.ExeFile = null;
                        Log("warn", "Nie utworzono pliku .exe: " + ex.Message);
                    }
                }

                string[] hashAlgos = new string[] { "crc32", "md5", "sha1", "sha256" };
                res.PatchHashes = HashFileMulti(outFull, hashAlgos, null);
                Log("info", "Suma SHA-256 patcha: " + res.PatchHashes["sha256"]);
                if (res.ExeFile != null) res.ExeHashes = HashFileMulti(res.ExeFile, hashAlgos, null);
                if (o.WriteChecksumFile)
                {
                    StringBuilder sb = new StringBuilder();
                    sb.Append(res.PatchHashes["sha256"] + " *" + System.IO.Path.GetFileName(outFull) + "\r\n");
                    if (res.ExeFile != null && res.ExeHashes != null) sb.Append(res.ExeHashes["sha256"] + " *" + System.IO.Path.GetFileName(res.ExeFile) + "\r\n");
                    res.ChecksumFile = System.IO.Path.Combine(outDir, System.IO.Path.GetFileNameWithoutExtension(outFull) + ".sha256");
                    File.WriteAllText(res.ChecksumFile, sb.ToString(), new UTF8Encoding(false));
                    Log("info", "Plik z sumami: " + res.ChecksumFile);
                }
                Report(1, "Gotowe", true);
                Log("info", "Czas budowy: " + (DateTime.Now - started).TotalSeconds.ToString("0.0") + " s");
                return res;
            }
            finally
            {
                try { Directory.Delete(work, true); } catch { }
            }
        }
#endif
    }
    // ───────────────────────────── interfejs ─────────────────────────────

    /// <summary>
    /// Normalne (nowoczesne) okno wyboru folderu Windows – to samo, co w Eksploratorze (IFileOpenDialog + FOS_PICKFOLDERS),
    /// z paskiem adresu, szybkim dostępem, wyszukiwarką i przyciskiem „Nowy folder”. .NET Framework 4.x pokazuje w FolderBrowserDialog
    /// stare okno-drzewko („Przeglądanie w poszukiwaniu folderu”), dlatego wołamy COM bezpośrednio.
    /// Gdy COM się nie uda (np. Windows XP) – spadamy do FolderBrowserDialog.
    /// </summary>
    static class FolderPicker
    {
        [ComImport, Guid("DC1C5A9C-E88A-4DDE-A5A1-60F82A20AEF7")]
        class FileOpenDialogCom { }

        [ComImport, Guid("42F85136-DB7E-439C-85F1-E4075D135FC8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        interface IFileDialog
        {
            [PreserveSig] int Show(IntPtr hwndOwner);
            void SetFileTypes(uint cFileTypes, IntPtr rgFilterSpec);
            void SetFileTypeIndex(uint iFileType);
            void GetFileTypeIndex(out uint piFileType);
            void Advise(IntPtr pfde, out uint pdwCookie);
            void Unadvise(uint dwCookie);
            void SetOptions(uint fos);
            void GetOptions(out uint pfos);
            void SetDefaultFolder(IShellItem psi);
            void SetFolder(IShellItem psi);
            void GetFolder(out IShellItem ppsi);
            void GetCurrentSelection(out IShellItem ppsi);
            void SetFileName([MarshalAs(UnmanagedType.LPWStr)] string pszName);
            void GetFileName([MarshalAs(UnmanagedType.LPWStr)] out string pszName);
            void SetTitle([MarshalAs(UnmanagedType.LPWStr)] string pszTitle);
            void SetOkButtonLabel([MarshalAs(UnmanagedType.LPWStr)] string pszText);
            void SetFileNameLabel([MarshalAs(UnmanagedType.LPWStr)] string pszLabel);
            void GetResult(out IShellItem ppsi);
            void AddPlace(IShellItem psi, int fdap);
            void SetDefaultExtension([MarshalAs(UnmanagedType.LPWStr)] string pszDefaultExtension);
            void Close(int hr);
            void SetClientGuid(ref Guid guid);
            void ClearClientData();
            void SetFilter(IntPtr pFilter);
        }

        [ComImport, Guid("43826D1E-E718-42EE-BC55-A1E261C37BFE"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        interface IShellItem
        {
            void BindToHandler(IntPtr pbc, ref Guid bhid, ref Guid riid, out IntPtr ppv);
            void GetParent(out IShellItem ppsi);
            void GetDisplayName(uint sigdnName, [MarshalAs(UnmanagedType.LPWStr)] out string ppszName);
            void GetAttributes(uint sfgaoMask, out uint psfgaoAttribs);
            void Compare(IShellItem psi, uint hint, out int piOrder);
        }

        [DllImport("shell32.dll", CharSet = CharSet.Unicode, PreserveSig = false)]
        static extern void SHCreateItemFromParsingName(string pszPath, IntPtr pbc, ref Guid riid, out IShellItem ppv);

        const uint FOS_PICKFOLDERS = 0x20, FOS_FORCEFILESYSTEM = 0x40, FOS_PATHMUSTEXIST = 0x800, FOS_NOCHANGEDIR = 0x8;
        const uint SIGDN_FILESYSPATH = 0x80058000;

        /// <summary>Pokazuje okno wyboru folderu. Zwraca null po anulowaniu.</summary>
        public static string Pick(IWin32Window owner, string title, string startPath)
        {
            string start = NearestExisting(startPath);
            try
            {
                IFileDialog dlg = (IFileDialog)new FileOpenDialogCom();
                try
                {
                    uint opts;
                    dlg.GetOptions(out opts);
                    dlg.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_NOCHANGEDIR);
                    if (!string.IsNullOrEmpty(title)) dlg.SetTitle(title);
                    if (start != null)
                    {
                        try
                        {
                            Guid iid = new Guid("43826D1E-E718-42EE-BC55-A1E261C37BFE");
                            IShellItem folder;
                            SHCreateItemFromParsingName(start, IntPtr.Zero, ref iid, out folder);
                            dlg.SetFolder(folder);
                        }
                        catch { }
                    }
                    IntPtr hwnd = owner != null ? owner.Handle : IntPtr.Zero;
                    int hr = dlg.Show(hwnd);
                    if (hr != 0) return null; // 0x800704C7 = anulowano
                    IShellItem item;
                    dlg.GetResult(out item);
                    string path;
                    item.GetDisplayName(SIGDN_FILESYSPATH, out path);
                    return path;
                }
                finally
                {
                    Marshal.ReleaseComObject(dlg);
                }
            }
            catch (COMException) { }
            catch (InvalidCastException) { }
            catch (EntryPointNotFoundException) { }
            catch (DllNotFoundException) { }

            using (FolderBrowserDialog d = new FolderBrowserDialog())
            {
                d.Description = title;
                d.ShowNewFolderButton = true;
                if (start != null) d.SelectedPath = start;
                return d.ShowDialog(owner) == DialogResult.OK ? d.SelectedPath : null;
            }
        }

        /// <summary>Najbliższy istniejący folder (sam podany albo jego rodzic) – żeby okno otwierało się tam, gdzie użytkownik był.</summary>
        static string NearestExisting(string p)
        {
            try
            {
                if (string.IsNullOrEmpty(p)) return null;
                p = p.Trim().Trim('"');
                while (p.Length > 0 && !Directory.Exists(p))
                {
                    string parent = System.IO.Path.GetDirectoryName(p);
                    if (string.IsNullOrEmpty(parent) || parent == p) return null;
                    p = parent;
                }
                return p.Length > 0 ? p : null;
            }
            catch { return null; }
        }
    }

    /// <summary>Ikona okien programu: ta sama, która jest wstawiona do pliku .exe (lite\icon.ico → /win32icon).</summary>
    static class AppIcon
    {
        static Icon cached;
        static bool tried;

        public static Icon Get()
        {
            if (!tried)
            {
                tried = true;
                try { cached = Icon.ExtractAssociatedIcon(Application.ExecutablePath); }
                catch { cached = null; }
            }
            return cached;
        }
    }

    /// <summary>Paleta kolorów: motyw ciemny i jasny (przełączany przyciskiem w oknie, zapamiętywany w settings.ini).</summary>
    static class Theme
    {
        public static bool Dark = true;
        public static Color Bg, Panel, PanelOff, Fg, Muted, Border, Accent, Disabled, OffFill, PrimaryOffBg, PrimaryOffFg, Error, Ok, Track;

        public static void Set(bool dark)
        {
            Dark = dark;
            Accent = Color.FromArgb(124, 92, 255);
            if (dark)
            {
                Bg = Color.FromArgb(11, 16, 32);
                Panel = Color.FromArgb(20, 27, 45);
                PanelOff = Color.FromArgb(16, 22, 38);
                Fg = Color.FromArgb(226, 232, 240);
                Muted = Color.FromArgb(148, 163, 184);
                Border = Color.FromArgb(60, 72, 100);
                Disabled = Color.FromArgb(125, 138, 163);   // wyłączone, ale nadal czytelne na ciemnym tle
                OffFill = Color.FromArgb(70, 80, 108);
                PrimaryOffBg = Color.FromArgb(62, 54, 118);
                PrimaryOffFg = Color.FromArgb(196, 190, 230);
                Error = Color.FromArgb(253, 164, 175);
                Ok = Color.FromArgb(110, 231, 183);
                Track = Color.FromArgb(24, 32, 52);
            }
            else
            {
                Bg = Color.FromArgb(244, 246, 251);
                Panel = Color.FromArgb(255, 255, 255);
                PanelOff = Color.FromArgb(235, 238, 245);
                Fg = Color.FromArgb(17, 24, 39);
                Muted = Color.FromArgb(87, 99, 122);
                Border = Color.FromArgb(196, 204, 220);
                Disabled = Color.FromArgb(118, 128, 148);
                OffFill = Color.FromArgb(190, 197, 214);
                PrimaryOffBg = Color.FromArgb(176, 166, 236);
                PrimaryOffFg = Color.FromArgb(255, 255, 255);
                Error = Color.FromArgb(190, 18, 60);
                Ok = Color.FromArgb(4, 120, 87);
                Track = Color.FromArgb(222, 227, 238);
            }
        }

        /// <summary>Czy Windows używa ciemnego motywu aplikacji (domyślny wybór przy pierwszym uruchomieniu).</summary>
        public static bool SystemPrefersDark()
        {
            try
            {
                object v = Registry.GetValue(@"HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "AppsUseLightTheme", 1);
                if (v is int) return (int)v == 0;
            }
            catch { }
            return true;
        }
    }

    /// <summary>Przycisk rysowany samodzielnie – kolory z motywu, także w stanie wyłączonym (systemowy przycisk robił tekst nieczytelny).</summary>
    class ThemedButton : Button
    {
        public bool Primary;
        bool hot, down;

        public ThemedButton()
        {
            SetStyle(ControlStyles.UserPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.AllPaintingInWmPaint | ControlStyles.ResizeRedraw, true);
        }
        protected override void OnMouseEnter(EventArgs e) { hot = true; Invalidate(); base.OnMouseEnter(e); }
        protected override void OnMouseLeave(EventArgs e) { hot = false; down = false; Invalidate(); base.OnMouseLeave(e); }
        protected override void OnMouseDown(MouseEventArgs e) { down = true; Invalidate(); base.OnMouseDown(e); }
        protected override void OnMouseUp(MouseEventArgs e) { down = false; Invalidate(); base.OnMouseUp(e); }
        protected override void OnEnabledChanged(EventArgs e) { Invalidate(); base.OnEnabledChanged(e); }
        protected override void OnGotFocus(EventArgs e) { Invalidate(); base.OnGotFocus(e); }
        protected override void OnLostFocus(EventArgs e) { Invalidate(); base.OnLostFocus(e); }

        static Color Mix(Color a, Color b, double t)
        {
            return Color.FromArgb((int)(a.R + (b.R - a.R) * t), (int)(a.G + (b.G - a.G) * t), (int)(a.B + (b.B - a.B) * t));
        }

        protected override void OnPaint(PaintEventArgs e)
        {
            Graphics g = e.Graphics;
            g.Clear(Parent != null ? Parent.BackColor : Theme.Bg);
            Rectangle r = new Rectangle(0, 0, Width - 1, Height - 1);
            Color back, fore, border;
            if (!Enabled)
            {
                back = Primary ? Theme.PrimaryOffBg : Theme.PanelOff;
                fore = Primary ? Theme.PrimaryOffFg : Theme.Disabled;
                border = Primary ? Theme.PrimaryOffBg : Theme.Border;
            }
            else if (Primary)
            {
                back = down ? Mix(Theme.Accent, Color.Black, 0.2) : hot ? Mix(Theme.Accent, Color.White, 0.15) : Theme.Accent;
                fore = Color.White;
                border = back;
            }
            else
            {
                back = down ? Mix(Theme.Panel, Theme.Accent, 0.30) : hot ? Mix(Theme.Panel, Theme.Accent, 0.15) : Theme.Panel;
                fore = Theme.Fg;
                border = hot ? Theme.Accent : Theme.Border;
            }
            using (SolidBrush br = new SolidBrush(back)) g.FillRectangle(br, r);
            using (Pen pen = new Pen(border)) g.DrawRectangle(pen, r);
            TextRenderer.DrawText(g, Text, Font, ClientRectangle, fore,
                TextFormatFlags.HorizontalCenter | TextFormatFlags.VerticalCenter | TextFormatFlags.EndEllipsis | TextFormatFlags.NoPrefix);
            if (Focused && Enabled) ControlPaint.DrawFocusRectangle(g, Rectangle.Inflate(ClientRectangle, -3, -3));
        }
    }

    /// <summary>Wspólne rysowanie pól wyboru i przycisków opcji w kolorach motywu (także wyłączonych – tekst zawsze widoczny).</summary>
    static class TogglePaint
    {
        public const int Box = 16;
        public const int Gap = 8;

        public static Size Measure(Control c)
        {
            Size t = TextRenderer.MeasureText(c.Text, c.Font, new Size(int.MaxValue, int.MaxValue), TextFormatFlags.NoPrefix);
            return new Size(Box + Gap + t.Width + 6, Math.Max(22, t.Height + 6));
        }

        public static void Draw(Control c, Graphics g, bool radio, bool chk, bool hot)
        {
            bool en = c.Enabled;
            g.Clear(c.Parent != null ? c.Parent.BackColor : Theme.Bg);
            g.SmoothingMode = SmoothingMode.AntiAlias;
            int y = (c.Height - Box) / 2;
            Rectangle box = new Rectangle(1, y, Box - 2, Box - 2);
            Color border = !en ? Theme.Disabled : (chk || hot) ? Theme.Accent : Theme.Muted;
            Color fill = !en ? (chk ? Theme.OffFill : Theme.PanelOff) : (chk ? Theme.Accent : Theme.Panel);
            using (SolidBrush br = new SolidBrush(fill))
            using (Pen pen = new Pen(border, 1.5f))
            {
                if (radio)
                {
                    g.FillEllipse(br, box);
                    g.DrawEllipse(pen, box);
                }
                else
                {
                    g.FillRectangle(br, box);
                    g.DrawRectangle(pen, box);
                }
            }
            if (chk)
            {
                using (Pen mark = new Pen(Color.White, 2f))
                using (SolidBrush dot = new SolidBrush(Color.White))
                {
                    if (radio) g.FillEllipse(dot, new Rectangle(box.X + 4, box.Y + 4, box.Width - 8, box.Height - 8));
                    else g.DrawLines(mark, new Point[] { new Point(box.X + 3, box.Y + 7), new Point(box.X + 6, box.Y + 10), new Point(box.X + 11, box.Y + 4) });
                }
            }
            Rectangle tr = new Rectangle(Box + Gap, 0, Math.Max(10, c.Width - Box - Gap), c.Height);
            TextRenderer.DrawText(g, c.Text, c.Font, tr, en ? Theme.Fg : Theme.Disabled,
                TextFormatFlags.Left | TextFormatFlags.VerticalCenter | TextFormatFlags.EndEllipsis | TextFormatFlags.NoPrefix);
            if (c.Focused) ControlPaint.DrawFocusRectangle(g, new Rectangle(tr.X - 2, 1, Math.Max(10, c.Width - tr.X), c.Height - 2));
        }
    }

    class ThemedCheck : CheckBox
    {
        bool hot;
        public ThemedCheck()
        {
            SetStyle(ControlStyles.UserPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.AllPaintingInWmPaint | ControlStyles.ResizeRedraw, true);
        }
        public override Size GetPreferredSize(Size proposedSize) { return TogglePaint.Measure(this); }
        protected override void OnMouseEnter(EventArgs e) { hot = true; Invalidate(); base.OnMouseEnter(e); }
        protected override void OnMouseLeave(EventArgs e) { hot = false; Invalidate(); base.OnMouseLeave(e); }
        protected override void OnEnabledChanged(EventArgs e) { Invalidate(); base.OnEnabledChanged(e); }
        protected override void OnGotFocus(EventArgs e) { Invalidate(); base.OnGotFocus(e); }
        protected override void OnLostFocus(EventArgs e) { Invalidate(); base.OnLostFocus(e); }
        protected override void OnPaint(PaintEventArgs e) { TogglePaint.Draw(this, e.Graphics, false, Checked, hot && Enabled); }
    }

    class ThemedRadio : RadioButton
    {
        bool hot;
        public ThemedRadio()
        {
            SetStyle(ControlStyles.UserPaint | ControlStyles.OptimizedDoubleBuffer | ControlStyles.AllPaintingInWmPaint | ControlStyles.ResizeRedraw, true);
        }
        public override Size GetPreferredSize(Size proposedSize) { return TogglePaint.Measure(this); }
        protected override void OnMouseEnter(EventArgs e) { hot = true; Invalidate(); base.OnMouseEnter(e); }
        protected override void OnMouseLeave(EventArgs e) { hot = false; Invalidate(); base.OnMouseLeave(e); }
        protected override void OnEnabledChanged(EventArgs e) { Invalidate(); base.OnEnabledChanged(e); }
        protected override void OnGotFocus(EventArgs e) { Invalidate(); base.OnGotFocus(e); }
        protected override void OnLostFocus(EventArgs e) { Invalidate(); base.OnLostFocus(e); }
        protected override void OnPaint(PaintEventArgs e) { TogglePaint.Draw(this, e.Graphics, true, Checked, hot && Enabled); }
    }

    class FlatProgress : Control
    {
        double v;
        public FlatProgress()
        {
            SetStyle(ControlStyles.OptimizedDoubleBuffer | ControlStyles.AllPaintingInWmPaint | ControlStyles.UserPaint, true);
            Height = 12;
        }
        public double Value
        {
            get { return v; }
            set { v = Math.Max(0, Math.Min(1, value)); Invalidate(); }
        }
        protected override void OnPaint(PaintEventArgs e)
        {
            e.Graphics.Clear(Theme.Track);
            int w = (int)(Width * v);
            if (w > 0)
            {
                using (LinearGradientBrush br = new LinearGradientBrush(new Rectangle(0, 0, Math.Max(w, 2), Math.Max(Height, 2)), Color.FromArgb(139, 92, 246), Color.FromArgb(6, 182, 212), 0f))
                    e.Graphics.FillRectangle(br, 0, 0, w, Height);
            }
        }
    }

    class MainForm : Form
    {
        [DllImport("dwmapi.dll")]
        static extern int DwmSetWindowAttribute(IntPtr hwnd, int attr, ref int value, int size);
        [DllImport("uxtheme.dll", CharSet = CharSet.Unicode)]
        static extern int SetWindowTheme(IntPtr hwnd, string subAppName, string subIdList);

        TextBox tbPatch, tbRoot, tbOut, log;
        ThemedButton bPatch, bRoot, bRootFile, bOut, bApply, bCancel, bClear, bExe, bTheme, bVerify;
#if !APPLY_ONLY
        ThemedButton bBuild;
#endif
        Label lblStep2;
        ThemedRadio rbFolder, rbInPlace;
        ThemedCheck cbRootFolder, cbLayout, cbBackup, cbForce;
        Label lblInfo, lblStatus, lblStep1;
        Label lblOrigStatus;   // 1.10.0: pod polem „Oryginał” – czy wskazany plik/folder jest zgodny z patchem
        Engine origEngine;     // sprawdzanie zgodności oryginału (osobny wątek; poprzednie jest anulowane)
        int origSeq;
        string origKind = "";  // "" | busy | ok | bad | none
        readonly List<Control> mutedLabels = new List<Control>();
        readonly List<Control> repaintList = new List<Control>();
        FlatProgress prog;
        PatchManifest manifest;
        bool infoIsError;
        string embedded;       // tryb samodzielnego patchera: wypakowany (tymczasowy) plik .xdp wbudowany w ten program
        string resolvedPatch;  // plik .xdp użyty do odczytu/stosowania (dla .exe z patchem – wypakowana kopia)
        bool lockedPatch;      // 1.10.0: patch ma opis oryginału (plik wykonawczy) – oryginał jest wymagany i sprawdzany przed zastosowaniem
        Engine engine;
        Thread worker;
        readonly string settingsFile = System.IO.Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "XDeltaPatcherLite", "settings.ini");

        public MainForm(string initialPatch, string embeddedPatch)
        {
            embedded = embeddedPatch;
            Theme.Set(ReadThemeSetting());
#if APPLY_ONLY
            Text = "XDelta Patcher Mini v" + typeof(MainForm).Assembly.GetName().Version.ToString(3);
#else
            Text = "XDelta Patcher Lite v" + typeof(MainForm).Assembly.GetName().Version.ToString(3);
#endif
            Font = new Font("Segoe UI", 9F);
            Icon = AppIcon.Get();
            BackColor = Theme.Bg;
            ForeColor = Theme.Fg;
            ClientSize = new Size(760, 760);
            MinimumSize = new Size(640, 680);
            StartPosition = FormStartPosition.CenterScreen;
            AllowDrop = true;
            DragEnter += OnDragEnter;
            DragDrop += OnDragDrop;

            TableLayoutPanel t = new TableLayoutPanel();
            t.Dock = DockStyle.Fill;
            t.Padding = new Padding(18, 14, 18, 14);
            t.ColumnCount = 2;
            t.ColumnStyles.Add(new ColumnStyle(SizeType.Percent, 100));
            t.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));
            Controls.Add(t);

            Label title = new Label();
#if APPLY_ONLY
            title.Text = embedded != null ? "XDelta Patcher" : "XDelta Patcher Mini";
#else
            title.Text = embedded != null ? "XDelta Patcher" : "XDelta Patcher Lite";
#endif
            title.Font = new Font("Segoe UI Semibold", 16F);
            title.AutoSize = true;
            bTheme = MakeButton("", false);
            bTheme.Width = 130;
            bTheme.Anchor = AnchorStyles.Top | AnchorStyles.Right;
            bTheme.Click += delegate { Theme.Set(!Theme.Dark); ApplyTheme(); SaveSettings(); };
#if !APPLY_ONLY
            if (embedded == null)
            {
                bBuild = MakeButton("Buduj patch…", true);
                bBuild.Width = 120;
                bBuild.Anchor = AnchorStyles.Top | AnchorStyles.Right;
                bBuild.Click += delegate { OpenBuildForm(); };
                FlowLayoutPanel head = new FlowLayoutPanel();
                head.AutoSize = true;
                head.WrapContents = false;
                head.Anchor = AnchorStyles.Top | AnchorStyles.Right;
                head.Margin = new Padding(0);
                head.Controls.Add(bBuild);
                head.Controls.Add(bTheme);
                AddRow(t, title, head);
            }
            else AddRow(t, title, bTheme);
#else
            AddRow(t, title, bTheme);
#endif
#if APPLY_ONLY
            // Mini: sam interfejs – bez opisów
#else
            Label sub = new Label();
            sub.Text = embedded != null
                    ? "Samodzielny patcher: patch jest wbudowany w ten program · wskaż folder albo plik z oryginałem i zastosuj"
                    : "Stosowanie i budowanie patchy .xdp (także pojedynczych plików) · xdelta 3.3.0 · przeciągnij tu plik .xdp, foldery lub pojedynczy plik oryginału";
            sub.AutoSize = true;
            sub.MaximumSize = new Size(700, 0);
            sub.Margin = new Padding(3, 0, 3, 8);
            mutedLabels.Add(sub);
            AddSpan(t, sub);
#endif

#if APPLY_ONLY
            lblStep1 = Heading(embedded != null ? "1. Patch" : "1. Plik patcha (.xdp)");
#else
            lblStep1 = Heading(embedded != null ? "1. Patch (wbudowany w program)" : "1. Plik patcha (.xdp lub .exe z patchem)");
#endif
            AddSpan(t, lblStep1);
            tbPatch = MakeBox();
            bPatch = MakeButton("Wybierz…", false);
            bPatch.Click += delegate { PickPatch(); };
            tbPatch.Leave += delegate { LoadPatchInfo(); };
            AddRow(t, tbPatch, bPatch);
            lblInfo = new Label();
            lblInfo.AutoSize = true;
            lblInfo.MaximumSize = new Size(700, 0);
            lblInfo.Margin = new Padding(3, 2, 3, 6);
            mutedLabels.Add(lblInfo);
            AddSpan(t, lblInfo);

            lblStep2 = Heading("2. Oryginał (folder lub plik)");
            AddSpan(t, lblStep2);
            tbRoot = MakeBox();
            // (1.9.0) oryginałem może być FOLDER albo POJEDYNCZY PLIK – dwa przyciski, jak w oknie „Buduj patch”
            bRoot = MakeButton("Folder…", false); bRoot.Width = 80;
            bRootFile = MakeButton("Plik…", false); bRootFile.Width = 70;
            bRoot.Click += delegate { PickFolder(tbRoot, "Folder główny (oryginał)"); SuggestOut(); RefreshOrigStatus(); };
            bRootFile.Click += delegate { PickAnyFile(tbRoot, "Plik oryginalny"); SuggestOut(); RefreshOrigStatus(); };
            tbRoot.Leave += delegate { SuggestOut(); RefreshOrigStatus(); };
            AddRow(t, tbRoot, Pair(bRoot, bRootFile));
            lblOrigStatus = new Label();
            lblOrigStatus.AutoSize = true;
            lblOrigStatus.MaximumSize = new Size(700, 0);
            lblOrigStatus.Margin = new Padding(3, 2, 3, 4);
            AddSpan(t, lblOrigStatus);

            AddSpan(t, Heading("3. Gdzie zapisać"));
            FlowLayoutPanel modes = new FlowLayoutPanel();
            modes.AutoSize = true;
            modes.WrapContents = false;
            rbFolder = new ThemedRadio();
#if APPLY_ONLY
            rbFolder.Text = "Nowy folder";
#else
            rbFolder.Text = "Nowy folder (struktura zachowana)";
#endif
            rbFolder.AutoSize = true;
            rbFolder.Checked = true;
            rbInPlace = new ThemedRadio();
#if APPLY_ONLY
            rbInPlace.Text = "W miejscu";
#else
            rbInPlace.Text = "W miejscu (z kopią zapasową)";
#endif
            rbInPlace.AutoSize = true;
            rbFolder.CheckedChanged += delegate { UpdateEnabled(); };
            modes.Controls.Add(rbFolder);
            modes.Controls.Add(rbInPlace);
            AddSpan(t, modes);
            tbOut = MakeBox();
            bOut = MakeButton("Wybierz…", false);
            bOut.Click += delegate { PickFolder(tbOut, "Folder wyjściowy"); };
            AddRow(t, tbOut, bOut);

            FlowLayoutPanel opts = new FlowLayoutPanel();
            opts.FlowDirection = FlowDirection.TopDown;
            opts.AutoSize = true;
            opts.WrapContents = false;
            cbRootFolder = new ThemedCheck();
            cbRootFolder.Text = "Odtwórz folder główny z patcha";
            cbRootFolder.AutoSize = true;
            cbRootFolder.Checked = true;
            cbRootFolder.Enabled = false;
            cbLayout = new ThemedCheck();
            cbLayout.Text = "Odtwórz strukturę folderu z patcha";
            cbLayout.AutoSize = true;
            cbLayout.Checked = true;
            cbLayout.Enabled = false;
            cbBackup = new ThemedCheck();
#if APPLY_ONLY
            cbBackup.Text = "Kopia zapasowa";
#else
            cbBackup.Text = "Kopia zapasowa zastępowanych plików (_xdp_backup)";
#endif
            cbBackup.AutoSize = true;
            cbBackup.Checked = true;
            cbForce = new ThemedCheck();
#if APPLY_ONLY
            cbForce.Text = "Ignoruj niezgodność wersji";
#else
            cbForce.Text = "Ignoruj niezgodność wersji pliku (niezalecane)";
#endif
            cbForce.AutoSize = true;
            opts.Controls.Add(cbRootFolder);
            opts.Controls.Add(cbLayout);
            opts.Controls.Add(cbBackup);
            opts.Controls.Add(cbForce);
            AddSpan(t, opts);

            FlowLayoutPanel btns = new FlowLayoutPanel();
            btns.AutoSize = true;
            btns.Margin = new Padding(0, 10, 0, 6);
            bApply = MakeButton("Zastosuj patch", true);
            bApply.Width = 150;
            bApply.Height = 38;
            bApply.Click += delegate { StartApply(); };
            bCancel = MakeButton("Anuluj", false);
            bCancel.Width = 80;
            bCancel.Height = 38;
            bCancel.Enabled = false;
            bCancel.Click += delegate { if (engine != null) engine.Cancel(); };
            bClear = MakeButton("Wyczyść wszystko", false);
            bClear.Width = 130;
            bClear.Height = 38;
            bClear.Click += delegate { ClearAll(); };
            bVerify = MakeButton("Sprawdź patch", false);
            bVerify.Width = 110;
            bVerify.Height = 38;
            bVerify.Click += delegate { StartVerify(); };
            bExe = MakeButton("Zapisz jako .exe…", false);
            bExe.Width = 130;
            bExe.Height = 38;
            bExe.Click += delegate { SaveAsExe(); };
            btns.Controls.Add(bApply);
            btns.Controls.Add(bCancel);
            btns.Controls.Add(bClear);
            btns.Controls.Add(bVerify);
            if (embedded == null) btns.Controls.Add(bExe);
            AddSpan(t, btns);

            prog = new FlatProgress();
            prog.Dock = DockStyle.Top;
            prog.Margin = new Padding(3, 4, 3, 2);
            repaintList.Add(prog);
            AddSpan(t, prog);
            lblStatus = new Label();
            lblStatus.AutoSize = true;
            lblStatus.Text = "Gotowy.";
            lblStatus.MaximumSize = new Size(700, 0);
            mutedLabels.Add(lblStatus);
            AddSpan(t, lblStatus);

            log = new TextBox();
            log.Multiline = true;
            log.ReadOnly = true;
            log.ScrollBars = ScrollBars.Vertical;
            log.BorderStyle = BorderStyle.FixedSingle;
            log.Font = new Font("Consolas", 9F);
            log.Dock = DockStyle.Fill;
            log.Margin = new Padding(3, 6, 3, 3);
            log.HandleCreated += delegate { SetLogTheme(); };
            // ostatni wiersz (dziennik) zajmuje resztę miejsca
            t.RowStyles.Add(new RowStyle(SizeType.Percent, 100));
            t.RowCount = t.RowStyles.Count;
            t.Controls.Add(log, 0, t.RowCount - 1);
            t.SetColumnSpan(log, 2);

            LoadSettings();
            if (embedded != null)
            {
                tbPatch.Text = "(patch wbudowany w ten program)";
            }
            else if (!string.IsNullOrEmpty(initialPatch)) tbPatch.Text = initialPatch;
            ApplyTheme();
            LoadPatchInfo();
            UpdateEnabled();
            FormClosing += delegate(object s, FormClosingEventArgs ev)
            {
                if (worker != null && worker.IsAlive)
                {
                    if (MessageBox.Show("Trwa stosowanie patcha. Przerwać i zamknąć program?", "XDelta Patcher Lite", MessageBoxButtons.YesNo, MessageBoxIcon.Question) != DialogResult.Yes) { ev.Cancel = true; return; }
                    if (engine != null) engine.Cancel();
                }
                SaveSettings();
            };
        }

        // ---- motyw ----

        protected override void OnHandleCreated(EventArgs e)
        {
            base.OnHandleCreated(e);
            ApplyTitleBar();
        }

        /// <summary>Ciemny/jasny pasek tytułu okna (Windows 10 1809+ / 11; na starszych po cichu nic nie robi).</summary>
        void ApplyTitleBar()
        {
            try
            {
                if (!IsHandleCreated) return;
                int v = Theme.Dark ? 1 : 0;
                if (DwmSetWindowAttribute(Handle, 20, ref v, 4) != 0) DwmSetWindowAttribute(Handle, 19, ref v, 4);
            }
            catch { }
        }

        void ApplyTheme()
        {
            SuspendLayout();
            BackColor = Theme.Bg;
            ForeColor = Theme.Fg;
            foreach (Control c in mutedLabels) c.ForeColor = Theme.Muted;
            lblInfo.ForeColor = infoIsError ? Theme.Error : Theme.Muted;
            ColorOrigStatus();
            log.BackColor = Theme.Panel;
            log.ForeColor = Theme.Fg;
            SetLogTheme();
            bTheme.Text = Theme.Dark ? "Motyw: ciemny" : "Motyw: jasny";
            UpdateEnabled();
            ResumeLayout(true);
            ApplyTitleBar();
            Invalidate(true);
            foreach (Control c in repaintList) c.Invalidate();
        }

        /// <summary>Ciemne paski przewijania dziennika (gdy uchwyt kontrolki już istnieje).</summary>
        void SetLogTheme()
        {
            try { if (log != null && log.IsHandleCreated) SetWindowTheme(log.Handle, Theme.Dark ? "DarkMode_Explorer" : "Explorer", null); }
            catch { }
        }

        static bool ReadThemeSetting()
        {
            try
            {
                string f = System.IO.Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "XDeltaPatcherLite", "settings.ini");
                if (File.Exists(f))
                {
                    foreach (string line in File.ReadAllLines(f, Encoding.UTF8))
                    {
                        if (line == "theme=dark") return true;
                        if (line == "theme=light") return false;
                    }
                }
            }
            catch { }
            return Theme.SystemPrefersDark();
        }

        // ---- budowanie kontrolek ----

        void AddSpan(TableLayoutPanel t, Control c)
        {
            t.RowStyles.Add(new RowStyle(SizeType.AutoSize));
            t.RowCount = t.RowStyles.Count;
            t.Controls.Add(c, 0, t.RowCount - 1);
            t.SetColumnSpan(c, 2);
        }

        void AddRow(TableLayoutPanel t, Control box, Control btn)
        {
            t.RowStyles.Add(new RowStyle(SizeType.AutoSize));
            t.RowCount = t.RowStyles.Count;
            t.Controls.Add(box, 0, t.RowCount - 1);
            t.Controls.Add(btn, 1, t.RowCount - 1);
        }

        Label Heading(string text)
        {
            Label l = new Label();
            l.Text = text;
            l.AutoSize = true;
            l.Font = new Font("Segoe UI Semibold", 10F);
            l.Margin = new Padding(3, 10, 3, 3);
            return l;
        }

        TextBox MakeBox()
        {
            TextBox b = new TextBox();
            b.Dock = DockStyle.Fill;
            b.BorderStyle = BorderStyle.FixedSingle;
            b.Margin = new Padding(3, 3, 3, 3);
            return b;
        }

        ThemedButton MakeButton(string text, bool primary)
        {
            ThemedButton b = new ThemedButton();
            b.Text = text;
            b.Primary = primary;
            b.Height = 28;
            b.Width = 100;
            b.Cursor = Cursors.Hand;
            return b;
        }

        /// <summary>Pole tekstowe „włączone/wyłączone”: zamiast Enabled=false (systemowy szary tekst, nieczytelny na ciemnym tle) używamy ReadOnly + kolory motywu.</summary>
        static void SetBox(TextBox b, bool enabled)
        {
            b.ReadOnly = !enabled;
            b.TabStop = enabled;
            b.BackColor = enabled ? Theme.Panel : Theme.PanelOff;
            b.ForeColor = enabled ? Theme.Fg : Theme.Disabled;
        }

        // ---- logika interfejsu ----

        void UpdateEnabled()
        {
            bool busy = worker != null && worker.IsAlive;
            bool inplace = rbInPlace.Checked;
            SetBox(tbPatch, !busy && embedded == null);
            bPatch.Enabled = !busy && embedded == null;
            SetBox(tbRoot, !busy);
            bRoot.Enabled = bRootFile.Enabled = !busy;
            rbFolder.Enabled = rbInPlace.Enabled = !busy;
            SetBox(tbOut, !busy && !inplace);
            bOut.Enabled = !busy && !inplace;
            cbBackup.Enabled = !busy && inplace;
            cbForce.Enabled = !busy;
            cbRootFolder.Enabled = !busy && !inplace && manifest != null && manifest.RootFolder.Length > 0;
            cbLayout.Enabled = !busy && !inplace && manifest != null && manifest.HasLayout;
            bClear.Enabled = !busy;
            bApply.Enabled = !busy;
            bCancel.Enabled = busy;
            bExe.Enabled = !busy && manifest != null && embedded == null;
            bVerify.Enabled = !busy && manifest != null;
            bTheme.Enabled = true;
            foreach (Control c in new Control[] { bPatch, bRoot, bRootFile, bOut, bApply, bCancel, bClear, bExe, bVerify, bTheme, rbFolder, rbInPlace, cbRootFolder, cbLayout, cbBackup, cbForce })
                c.Invalidate();
#if !APPLY_ONLY
            if (bBuild != null) { bBuild.Enabled = !busy; bBuild.Invalidate(); }
#endif
            UpdateStep2();
        }

        /// <summary>Etykieta kroku 2: dla patcha bez delt oryginał nie jest potrzebny (folder główny staje się opcjonalny).</summary>
        void UpdateStep2()
        {
            if (lblStep2 == null) return;
            bool needs = manifest == null || Engine.NeedsOriginal(manifest) || lockedPatch;
            bool inplace = rbInPlace != null && rbInPlace.Checked;
#if APPLY_ONLY
            lblStep2.Text = needs ? "2. Oryginał (folder lub plik)" : (inplace ? "2. Folder lub plik docelowy" : "2. Oryginał (opcjonalnie)");
#else
            lblStep2.Text = needs ? "2. Oryginał (folder główny albo pojedynczy plik)" : (inplace ? "2. Folder lub plik docelowy (zostanie zapisany w nim)" : "2. Oryginał – opcjonalny (ten patch nie wymaga oryginału)");
#endif
        }

#if !APPLY_ONLY
        void OpenBuildForm()
        {
            if (worker != null && worker.IsAlive) return;
            string made = null;
            using (BuildForm f = new BuildForm())
            {
                f.ShowDialog(this);
                made = f.LastPatch;
            }
            Theme.Set(Theme.Dark);
            ApplyTheme();
            SaveSettings();
            if (made != null && File.Exists(made) && embedded == null)
            {
                tbPatch.Text = made;
                LoadPatchInfo();
            }
        }
#endif

        /// <summary>Sprawdza integralność patcha (sumy wpisów) bez oryginałów.</summary>
        void StartVerify()
        {
            if (manifest == null || resolvedPatch == null) return;
            log.Clear();
            prog.Value = 0;
            engine = new Engine();
            Engine eng = engine;
            string pf = resolvedPatch;
            eng.Log = delegate(string lvl, string msg) { UiPost(delegate { Append(lvl, msg); }); };
            eng.Progress = delegate(double v, string label) { UiPost(delegate { prog.Value = v; lblStatus.Text = label; }); };
            worker = new Thread(delegate()
            {
                int bad = -1, chk = 0, legacy = 0;
                string error = null;
                bool cancelled = false;
                try { bad = eng.VerifyPatch(pf, out chk, out legacy); }
                catch (CancelException) { cancelled = true; }
                catch (Exception ex) { error = ex.Message; }
                UiPost(delegate
                {
                    worker = null;
                    UpdateEnabled();
                    if (cancelled) { Append("warn", "Operacja została anulowana."); lblStatus.Text = "Anulowano."; return; }
                    if (error != null) { Append("error", error); lblStatus.Text = "Błąd."; MessageBox.Show(this, error, Text, MessageBoxButtons.OK, MessageBoxIcon.Error); return; }
                    lblStatus.Text = bad == 0 ? "Patch nienaruszony." : "Patch uszkodzony!";
                    MessageBox.Show(this, bad == 0 ? "Patch jest nienaruszony (sprawdzono wpisów: " + chk + ")." + (legacy > 0 ? "\r\n" + legacy + " wpisów ze starszego patcha – sprawdzono tylko rozmiar." : "")
                        : "Patch jest USZKODZONY: " + bad + " z " + chk + " wpisów nie przeszło kontroli.\r\nPobierz plik ponownie.", "Sprawdzanie patcha", MessageBoxButtons.OK, bad == 0 ? MessageBoxIcon.Information : MessageBoxIcon.Error);
                });
            });
            worker.IsBackground = true;
            worker.SetApartmentState(ApartmentState.MTA);
            worker.Start();
            UpdateEnabled();
        }

        void SetInfo(string text, bool isError)
        {
            infoIsError = isError;
            lblInfo.Text = text;
            lblInfo.ForeColor = isError ? Theme.Error : Theme.Muted;
        }

        /// <summary>Czyści wszystko: ścieżki, informacje o patchu, postęp i dziennik.</summary>
        void ClearAll()
        {
            if (worker != null && worker.IsAlive) return;
            if (embedded == null)
            {
                tbPatch.Text = "";
                manifest = null;
                resolvedPatch = null;
                SetInfo("", false);
            }
            tbRoot.Text = "";
            tbOut.Text = "";
            log.Clear();
            prog.Value = 0;
            lblStatus.Text = "Gotowy.";
            cbForce.Checked = false;
            cbRootFolder.Checked = true;
            cbLayout.Checked = true;
            rbFolder.Checked = true;
            RefreshOrigStatus();
            UpdateEnabled();
        }

        void PickPatch()
        {
            using (OpenFileDialog d = new OpenFileDialog())
            {
                d.Title = "Wybierz plik patcha";
                d.Filter = "Patch XDelta (*.xdp)|*.xdp|Samodzielny patcher (*.exe)|*.exe|Wszystkie pliki (*.*)|*.*";
                if (File.Exists(tbPatch.Text)) d.InitialDirectory = System.IO.Path.GetDirectoryName(tbPatch.Text);
                if (d.ShowDialog(this) == DialogResult.OK) { tbPatch.Text = d.FileName; LoadPatchInfo(); }
            }
        }

        void PickFolder(TextBox target, string title)
        {
            string p = FolderPicker.Pick(this, title, target.Text);
            if (p != null) target.Text = p;
        }

        /// <summary>(1.9.0) Wybór pojedynczego pliku (dowolnego typu) jako oryginału.</summary>
        void PickAnyFile(TextBox target, string title)
        {
            using (OpenFileDialog d = new OpenFileDialog())
            {
                d.Title = title;
                d.Filter = "Wszystkie pliki (*.*)|*.*";
                if (File.Exists(target.Text)) d.InitialDirectory = System.IO.Path.GetDirectoryName(target.Text);
                if (d.ShowDialog(this) == DialogResult.OK) target.Text = d.FileName;
            }
        }

        static Control Pair(Control a, Control b)
        {
            FlowLayoutPanel f = new FlowLayoutPanel();
            f.AutoSize = true;
            f.WrapContents = false;
            f.Margin = new Padding(0);
            f.Controls.Add(a);
            f.Controls.Add(b);
            return f;
        }

        void LoadPatchInfo()
        {
            manifest = null;
            resolvedPatch = null;
            lockedPatch = false;
            SetInfo("", false);
            string p = embedded != null ? embedded : tbPatch.Text.Trim().Trim('"');
            if (p.Length == 0 || !File.Exists(p)) { UpdateEnabled(); return; }
            try
            {
                // samodzielny .exe z wbudowanym patchem (np. wskazany ręcznie): silnik czyta patch bezpośrednio z pliku
                // (Engine.OpenPatchZip), więc nic nie jest wypakowywane – wystarczy sprawdzić, że w pliku jest stopka
                if (embedded == null && p.EndsWith(".exe", StringComparison.OrdinalIgnoreCase))
                {
                    long stubLen, payloadLen;
                    // .exe z wbudowanym patchem (XDPEXE01 albo XDPEXE03 z opisem oryginału)
                    if (!Engine.ReadFooter(p, out stubLen, out payloadLen))
                    {
                        if (Engine.IsOldFormatFile(p)) throw new Exception(Engine.OldFormatMessage(p));
                        throw new Exception("Ten plik .exe nie zawiera wbudowanego patcha.");
                    }
                }
                manifest = Engine.ReadManifest(p);
                resolvedPatch = p;
                OriginalLock lkInfo = Engine.ReadLock(p);
                lockedPatch = lkInfo != null;
                int d = 0, a = 0, id = 0;
                long target = 0;
                foreach (PatchEntry e in manifest.Files)
                {
                    target += e.TargetSize;
                    if (e.Type == "delta") d++; else if (e.Identical) id++; else a++;
                }
#if APPLY_ONLY
                SetInfo((manifest.Name.Length > 0 ? manifest.Name + " · " : "") + manifest.Files.Count + " plików · wynik " + FormatBytes(target)
                    + (lockedPatch ? " · wymaga oryginału" : ""), false);
#else
                // (1.10.0) bez zapisu „struktura: … · folder główny: …” – to szczegóły, których nie trzeba pokazywać
                SetInfo((manifest.Name.Length > 0 ? manifest.Name + " · " : "") + manifest.Files.Count + " plików (delty " + d + ", nowe " + a + ", bez zmian " + id + ") · wynik " + FormatBytes(target)
                    + "\r\nPatch " + Engine.NeedsText(manifest) + (manifest.Pair ? " · para plików" : "")
                    + (manifest.Description.Length > 0 ? "\r\n" + manifest.Description : ""), false);
#endif
                if (embedded != null) Text = "XDelta Patcher – " + (manifest.Name.Length > 0 ? manifest.Name : "patch");
                SuggestOut();
            }
            catch (Exception ex)
            {
                SetInfo(ex.Message, true);
            }
            UpdateEnabled();
            RefreshOrigStatus();
        }

        void ColorOrigStatus()
        {
            if (lblOrigStatus == null) return;
            lblOrigStatus.ForeColor = origKind == "ok" ? Theme.Ok : origKind == "bad" ? Theme.Error : Theme.Muted;
        }

        void SetOrigStatus(string kind, string text)
        {
            origKind = kind;
            lblOrigStatus.Text = text;
            ColorOrigStatus();
        }

        /// <summary>
        /// (1.10.0) Pod polem „Oryginał”: czy wskazany plik / folder jest zgodny z patchem (opis oryginału z patcha albo sumy SHA-256 względem delt).
        /// Działa w osobnym wątku; kolejne wywołanie anuluje poprzednie.
        /// </summary>
        void RefreshOrigStatus()
        {
            if (lblOrigStatus == null) return;
            origSeq++;
            int my = origSeq;
            if (origEngine != null) origEngine.Cancel();
            origEngine = null;
            string root = tbRoot.Text.Trim().Trim('"');
            if (manifest == null || resolvedPatch == null || root.Length == 0) { SetOrigStatus("", ""); return; }
            if (!Directory.Exists(root) && !File.Exists(root)) { SetOrigStatus("bad", "Wskazany folder lub plik nie istnieje."); return; }
            SetOrigStatus("busy", "Sprawdzanie zgodności oryginału z patchem…");
            Engine eng = new Engine();
            origEngine = eng;
            string pf = resolvedPatch;
            eng.Progress = delegate(double v, string label) { UiPost(delegate { if (my == origSeq && origKind == "busy") lblOrigStatus.Text = "Sprawdzanie oryginału… " + (int)(v * 100) + "%"; }); };
            Thread th = new Thread(delegate()
            {
                OriginalCheck oc = null;
                string error = null;
                try { oc = eng.CheckOriginalCompat(pf, root); }
                catch (CancelException) { return; }
                catch (Exception ex) { error = ex.Message; }
                UiPost(delegate
                {
                    if (my != origSeq) return;
                    if (error != null) { SetOrigStatus("bad", "Nie udało się sprawdzić oryginału: " + error); return; }
                    string kind = oc.Kind == "none" ? "none" : oc.Ok ? "ok" : "bad";
#if APPLY_ONLY
                    string text = oc.Kind == "none" ? "Oryginał niepotrzebny"
                        : (oc.Ok ? (oc.State == "already" ? "Już załatany" : "Zgodny z patchem") : "Niezgodny z patchem")
                          + (oc.Checked > 0 ? " · " + (oc.Verified + oc.Already) + "/" + oc.Checked + " plików" : "");
#else
                    string text = oc.Kind == "none" ? oc.Message
                        : (oc.Ok ? (oc.State == "already" ? "Już załatany. " : "Zgodny z patchem. ") : "Niezgodny z patchem. ") + oc.Message;
#endif
                    SetOrigStatus(kind, text);
                });
            });
            th.IsBackground = true;
            th.Start();
        }

        /// <summary>Podpowiada folder wyjściowy (&lt;folder główny&gt;_patched), jeśli pole jest puste.</summary>
        void SuggestOut()
        {
            string root = tbRoot.Text.Trim().Trim('"').TrimEnd('\\', '/');
            if (tbOut.Text.Length > 0 || root.Length < 4) return;
            // (1.9.0) oryginał = plik → folder obok pliku, bez rozszerzenia (nie „plik.ext_patched”)
            if (File.Exists(root)) root = System.IO.Path.Combine(System.IO.Path.GetDirectoryName(root), System.IO.Path.GetFileNameWithoutExtension(root));
            tbOut.Text = root + "_patched";
        }

        static string FormatBytes(long n)
        {
            string[] u = new string[] { "B", "KB", "MB", "GB", "TB" };
            double v = n;
            int i = 0;
            while (v >= 1024 && i < u.Length - 1) { v /= 1024; i++; }
            return (i == 0 ? v.ToString("0") : v.ToString("0.##")) + " " + u[i];
        }

        void OnDragEnter(object sender, DragEventArgs e)
        {
            if (e.Data.GetDataPresent(DataFormats.FileDrop)) e.Effect = DragDropEffects.Copy;
        }

        void OnDragDrop(object sender, DragEventArgs e)
        {
            if (worker != null && worker.IsAlive) return;
            string[] paths = e.Data.GetData(DataFormats.FileDrop) as string[];
            if (paths == null) return;
            int folders = 0;
            foreach (string p in paths)
            {
                bool isPatchFile = p.EndsWith(".xdp", StringComparison.OrdinalIgnoreCase) || p.EndsWith(".exe", StringComparison.OrdinalIgnoreCase);
                if (File.Exists(p) && !isPatchFile && tbRoot.Text.Trim().Length == 0)
                {
                    // (1.9.0) upuszczony plik inny niż .xdp/.exe = pojedynczy oryginał
                    tbRoot.Text = p;
                    SuggestOut();
                }
                else if (Directory.Exists(p))
                {
                    // pierwszy upuszczony folder = folder główny, drugi = folder wyjściowy
                    if (folders == 0) { tbRoot.Text = p; SuggestOut(); }
                    else if (folders == 1 && rbFolder.Checked) tbOut.Text = p;
                    folders++;
                }
                else if (File.Exists(p) && embedded == null)
                {
                    tbPatch.Text = p;
                    LoadPatchInfo();
                }
            }
            RefreshOrigStatus();
        }

        /// <summary>Bezpieczne wywołanie w wątku interfejsu (okno mogło zostać zamknięte w trakcie pracy).</summary>
        void UiPost(Action a)
        {
            try
            {
                if (IsDisposed || !IsHandleCreated) return;
                BeginInvoke(a);
            }
            catch (ObjectDisposedException) { }
            catch (InvalidOperationException) { }
        }

        void Append(string level, string msg)
        {
            string prefix = level == "error" ? "[BŁĄD] " : level == "warn" ? "[!] " : level == "success" ? "[OK] " : "";
            log.AppendText(DateTime.Now.ToString("HH:mm:ss") + "  " + prefix + msg + "\r\n");
        }

        /// <summary>Zapisuje wczytany patch jako samodzielny program .exe (ten program + wbudowany patch).</summary>
        void SaveAsExe()
        {
            if (manifest == null || resolvedPatch == null) return;
            using (SaveFileDialog d = new SaveFileDialog())
            {
                d.Title = "Zapisz samodzielny patcher jako…";
                d.Filter = "Program (*.exe)|*.exe";
                d.DefaultExt = "exe";
                d.AddExtension = true;
                d.OverwritePrompt = true;
                string name = manifest.Name.Length > 0 ? manifest.Name : System.IO.Path.GetFileNameWithoutExtension(tbPatch.Text.Trim().Trim('"'));
                if (name.Length == 0) name = "patcher";
                foreach (char ch in System.IO.Path.GetInvalidFileNameChars()) name = name.Replace(ch.ToString(), "_");
                d.FileName = name + ".exe";
                if (d.ShowDialog(this) != DialogResult.OK) return;
                try
                {
                    Cursor = Cursors.WaitCursor;
                    Engine.MakeSelfExtractor(resolvedPatch, d.FileName);
                    long size = new FileInfo(d.FileName).Length;
                    Append("success", "Zapisano samodzielny patcher: " + d.FileName + " (" + FormatBytes(size) + ")");
                    MessageBox.Show(this, "Zapisano samodzielny patcher:\r\n" + d.FileName + "\r\n\r\nUruchomienie go wczytuje wbudowany patch – wystarczy wskazać folder z oryginalnymi plikami.", Text, MessageBoxButtons.OK, MessageBoxIcon.Information);
                }
                catch (Exception ex)
                {
                    Append("error", ex.Message);
                    MessageBox.Show(this, ex.Message, Text, MessageBoxButtons.OK, MessageBoxIcon.Error);
                }
                finally
                {
                    Cursor = Cursors.Default;
                }
            }
        }

        void StartApply()
        {
            string root = tbRoot.Text.Trim().Trim('"');
            string outDir = tbOut.Text.Trim().Trim('"');
            if (manifest == null || resolvedPatch == null) { MessageBox.Show(this, "Wskaż poprawny plik patcha (.xdp).", Text, MessageBoxButtons.OK, MessageBoxIcon.Warning); return; }
            bool needsOrig = Engine.NeedsOriginal(manifest) || lockedPatch;
            if ((needsOrig || rbInPlace.Checked || root.Length > 0) && !Directory.Exists(root) && !File.Exists(root))
            { MessageBox.Show(this, needsOrig ? "Wskaż folder główny z oryginalnymi plikami albo pojedynczy plik oryginału." : rbInPlace.Checked ? "Wskaż folder lub plik docelowy (tryb „w miejscu”)." : "Wskazany folder lub plik nie istnieje (możesz zostawić pole puste – ten patch nie wymaga oryginału).", Text, MessageBoxButtons.OK, MessageBoxIcon.Warning); return; }
            if (!rbInPlace.Checked && outDir.Length == 0) { MessageBox.Show(this, "Wskaż folder wyjściowy.", Text, MessageBoxButtons.OK, MessageBoxIcon.Warning); return; }
            if (rbInPlace.Checked)
            {
                string q = cbBackup.Checked
                    ? "Pliki w folderze głównym zostaną nadpisane (kopie zapasowe trafią do podfolderu _xdp_backup). Kontynuować?"
                    : "UWAGA: pliki w folderze głównym zostaną nadpisane BEZ kopii zapasowej. Kontynuować?";
                if (MessageBox.Show(this, q, Text, MessageBoxButtons.YesNo, MessageBoxIcon.Warning) != DialogResult.Yes) return;
            }

            ApplyOptions o = new ApplyOptions();
            o.PatchFile = resolvedPatch;
            o.RootDir = root;
            o.InPlace = rbInPlace.Checked;
            o.OutDir = outDir;
            o.Backup = cbBackup.Checked;
            o.Force = cbForce.Checked;
            o.UseRootFolder = cbRootFolder.Checked;
            o.UseLayout = cbLayout.Checked;

            origSeq++;
            if (origEngine != null) origEngine.Cancel(); // nie konkurujemy o dysk ze sprawdzaniem zgodności oryginału
            log.Clear();
            prog.Value = 0;
            SaveSettings();
            engine = new Engine();
            Engine eng = engine;
            eng.Log = delegate(string lvl, string msg) { UiPost(delegate { Append(lvl, msg); }); };
            eng.Progress = delegate(double v, string label) { UiPost(delegate { prog.Value = v; lblStatus.Text = label; }); };

            worker = new Thread(delegate()
            {
                ApplyCounts c = null;
                string dest = null, backup = null, error = null;
                bool cancelled = false;
                try { c = eng.Apply(o, out dest, out backup); }
                catch (CancelException) { cancelled = true; }
                catch (Exception ex) { error = ex.Message; }
                UiPost(delegate { Finished(c, dest, backup, error, cancelled); });
            });
            worker.IsBackground = true;
            worker.SetApartmentState(ApartmentState.MTA);
            worker.Start();
            UpdateEnabled();
        }

        void Finished(ApplyCounts c, string dest, string backup, string error, bool cancelled)
        {
            RefreshOrigStatus(); // po zastosowaniu (zwłaszcza „w miejscu”) oryginał mógł się zmienić
            worker = null;
            UpdateEnabled();
            if (cancelled) { Append("warn", "Operacja została anulowana."); lblStatus.Text = "Anulowano."; return; }
            if (error != null)
            {
                Append("error", error);
                lblStatus.Text = "Błąd.";
                MessageBox.Show(this, error, Text, MessageBoxButtons.OK, MessageBoxIcon.Error);
                return;
            }
            int okCount = c.Patched + c.Added + c.Already;
            bool ok = c.Failed == 0 && okCount > 0;
            bool warn = ok && (c.Missing > 0 || c.Mismatch > 0);
            lblStatus.Text = ok ? "Gotowe." : "Zakończono z błędami.";
            string msg = string.Format("Załatane: {0}\r\nNowe: {1}\r\nJuż załatane / bez zmian: {2}\r\nBrak źródła: {3}\r\nZła wersja: {4}\r\nBłędy: {5}",
                c.Patched, c.Added, c.Already, c.Missing, c.Mismatch, c.Failed);
            if (backup != null) msg += "\r\n\r\nKopie zapasowe: " + backup;
            if (dest != null) msg += "\r\n\r\nWynik: " + dest;
            MessageBox.Show(this, msg, ok ? (warn ? "Patch zastosowany z ostrzeżeniami" : "Patch zastosowany") : "Nie udało się zastosować patcha", MessageBoxButtons.OK, ok && !warn ? MessageBoxIcon.Information : MessageBoxIcon.Warning);
            if (okCount > 0 && dest != null && Directory.Exists(dest))
            {
                try { Process.Start("explorer.exe", "\"" + dest + "\""); } catch { }
            }
        }

        // ---- ustawienia (ostatnio użyte ścieżki, motyw) ----

        void LoadSettings()
        {
            try
            {
                if (!File.Exists(settingsFile)) return;
                foreach (string line in File.ReadAllLines(settingsFile, Encoding.UTF8))
                {
                    int i = line.IndexOf('=');
                    if (i <= 0) continue;
                    string k = line.Substring(0, i), v = line.Substring(i + 1);
                    if (k == "root") tbRoot.Text = v;
                    else if (k == "out") tbOut.Text = v;
                    else if (k == "inplace") rbInPlace.Checked = v == "1";
                    else if (k == "patch" && embedded == null && tbPatch.Text.Length == 0) tbPatch.Text = v;
                }
            }
            catch { }
        }

        void SaveSettings()
        {
            try
            {
                Directory.CreateDirectory(System.IO.Path.GetDirectoryName(settingsFile));
                File.WriteAllLines(settingsFile, new string[]
                {
                    "patch=" + (embedded == null && !tbPatch.Text.EndsWith(".exe", StringComparison.OrdinalIgnoreCase) ? tbPatch.Text : ""),
                    "root=" + tbRoot.Text, "out=" + tbOut.Text, "inplace=" + (rbInPlace.Checked ? "1" : "0"),
                    "theme=" + (Theme.Dark ? "dark" : "light")
                }, Encoding.UTF8);
            }
            catch { }
        }
    }

#if !APPLY_ONLY
    /// <summary>
    /// Okno „Buduj patch” (tylko wariant Lite „budowa + stosowanie”). Dwa rodzaje patcha:
    ///  – zmiany względem oryginału (delty xdelta; foldery albo para plików),
    ///  – tylko zmodyfikowane pliki (bez oryginału: każdy plik w całości, patch nie wymaga oryginału przy stosowaniu).
    /// </summary>
    class BuildForm : Form
    {
        [DllImport("dwmapi.dll")]
        static extern int DwmSetWindowAttribute(IntPtr hwnd, int attr, ref int value, int size);
        [DllImport("uxtheme.dll", CharSet = CharSet.Unicode)]
        static extern int SetWindowTheme(IntPtr hwnd, string subAppName, string subIdList);

        TextBox tbMod, tbOrig, tbOut, tbName, tbDesc, log;
        ThemedButton bModDir, bModFile, bOrigDir, bOrigFile, bOut, bBuild, bCancel, bClear, bClose, bTheme;
        ThemedRadio rbDelta, rbSolo, rbLocked;
        ThemedRadio rbLv0, rbLv3, rbLv6, rbLv9, rbSecDef, rbSecLzma, rbSecDjw, rbSecNone; // 1.11.0: kompresja patcha (poziom xdelta 0–9 + kompresja wtórna)
        Label lblComp, lblLevel, lblSec;
        bool wasLocked; bool exeBefore; // 1.10.0: pamięć stanu pola „samodzielny .exe” przy przełączaniu na plik wykonawczy
        ThemedCheck cbIdentical, cbRoot, cbLayout, cbExe, cbLockFast, cbSums;
        Label lblMode, lblOrigHead, lblStatus;
        readonly List<Control> muted = new List<Control>();
        FlatProgress prog;
        Engine engine;
        Thread worker;

        /// <summary>Ostatnio zbudowany patch (.xdp) – okno główne może go od razu wczytać.</summary>
        public string LastPatch;

        public BuildForm()
        {
            Text = "XDelta Patcher Lite – buduj patch";
            Font = new Font("Segoe UI", 9F);
            Icon = AppIcon.Get();
            BackColor = Theme.Bg;
            ForeColor = Theme.Fg;
            int wantH = 910; // 1.11.0: wyższe okno (doszła sekcja „Kompresja patcha”); na małym ekranie – tyle, ile się zmieści
            try { wantH = Math.Max(700, Math.Min(wantH, Screen.PrimaryScreen.WorkingArea.Height - 70)); } catch { }
            ClientSize = new Size(760, wantH);
            MinimumSize = new Size(640, 700);
            StartPosition = FormStartPosition.CenterParent;
            ShowInTaskbar = false;
            AllowDrop = true;
            DragEnter += delegate(object s, DragEventArgs e) { if (e.Data.GetDataPresent(DataFormats.FileDrop)) e.Effect = DragDropEffects.Copy; };
            DragDrop += OnDrop;

            TableLayoutPanel t = new TableLayoutPanel();
            t.Dock = DockStyle.Fill;
            t.Padding = new Padding(18, 14, 18, 14);
            t.ColumnCount = 2;
            t.ColumnStyles.Add(new ColumnStyle(SizeType.Percent, 100));
            t.ColumnStyles.Add(new ColumnStyle(SizeType.AutoSize));
            Controls.Add(t);

            Label title = new Label();
            title.Text = "Buduj patch";
            title.Font = new Font("Segoe UI Semibold", 16F);
            title.AutoSize = true;
            bTheme = Btn("", false);
            bTheme.Width = 130;
            bTheme.Anchor = AnchorStyles.Top | AnchorStyles.Right;
            bTheme.Click += delegate { Theme.Set(!Theme.Dark); ApplyTheme(); };
            AddRow(t, title, bTheme);

            AddSpan(t, Heading("Rodzaj patcha"));
            FlowLayoutPanel kinds = new FlowLayoutPanel();
            kinds.AutoSize = true;
            kinds.FlowDirection = FlowDirection.TopDown;
            kinds.WrapContents = false;
            rbDelta = new ThemedRadio();
            rbDelta.Text = "Zmiany względem oryginału (delty xdelta – mały patch, wymaga oryginału)";
            rbDelta.AutoSize = true;
            rbDelta.Checked = true;
            rbSolo = new ThemedRadio();
            rbSolo.Text = "Tylko zmodyfikowane pliki (bez oryginału – pełne kopie, patch nie wymaga oryginału)";
            rbSolo.AutoSize = true;
            rbLocked = new ThemedRadio();
            rbLocked.Text = "Oryginał inny + zmodyfikowane pliki (tylko .xdp – dowolny plik, pliki albo folder jako oryginał; bez niego patch się nie uruchomi)";
            rbLocked.AutoSize = true;
            rbDelta.CheckedChanged += delegate { UpdateEnabled(); };
            rbSolo.CheckedChanged += delegate { UpdateEnabled(); };
            rbLocked.CheckedChanged += delegate { UpdateEnabled(); };
            kinds.Controls.Add(rbDelta);
            kinds.Controls.Add(rbSolo);
            kinds.Controls.Add(rbLocked);
            AddSpan(t, kinds);
            lblMode = new Label();
            lblMode.AutoSize = true;
            lblMode.MaximumSize = new Size(700, 0);
            lblMode.Margin = new Padding(3, 2, 3, 4);
            muted.Add(lblMode);
            AddSpan(t, lblMode);

            AddSpan(t, Heading("1. Zmodyfikowane pliki (folder albo pojedynczy plik)"));
            tbMod = Box();
            bModDir = Btn("Folder…", false); bModDir.Width = 80;
            bModFile = Btn("Plik…", false); bModFile.Width = 70;
            bModDir.Click += delegate { PickFolder(tbMod, "Wybierz folder ze zmodyfikowanymi plikami"); AutoOut(); };
            bModFile.Click += delegate { PickFile(tbMod, "Wybierz zmodyfikowany plik"); AutoOut(); };
            tbMod.Leave += delegate { AutoOut(); };
            AddRow(t, tbMod, Pair(bModDir, bModFile));

            lblOrigHead = Heading("2. Oryginał (folder albo pojedynczy plik – ten sam rodzaj co wyżej)");
            AddSpan(t, lblOrigHead);
            tbOrig = Box();
            bOrigDir = Btn("Folder…", false); bOrigDir.Width = 80;
            bOrigFile = Btn("Plik…", false); bOrigFile.Width = 70;
            bOrigDir.Click += delegate { PickFolder(tbOrig, "Wybierz folder główny z oryginalnymi plikami"); };
            bOrigFile.Click += delegate { PickFile(tbOrig, "Wybierz oryginalny plik"); };
            AddRow(t, tbOrig, Pair(bOrigDir, bOrigFile));

            AddSpan(t, Heading("3. Plik patcha (.xdp)"));
            tbOut = Box();
            bOut = Btn("Zapisz jako…", false);
            bOut.Width = 100;
            bOut.Click += delegate { PickOut(); };
            AddRow(t, tbOut, bOut);

            AddSpan(t, Heading("4. Nazwa i opis (opcjonalnie)"));
            tbName = Box();
            AddSpan(t, tbName);
            tbDesc = Box();
            AddSpan(t, tbDesc);

            // 1.11.0: kompresja patcha – te same ustawienia xdelta co w pełnej wersji (poziom 0–9, kompresja wtórna)
            AddSpan(t, Heading("5. Kompresja patcha (mniejszy plik)"));
            FlowLayoutPanel lvRow = HRow();
            lblLevel = RowLabel("Poziom:");
            rbLv0 = Rad("Brak (0)", false);
            rbLv3 = Rad("Szybka (3)", false);
            rbLv6 = Rad("Standardowa (6)", false);
            rbLv9 = Rad("Maksymalna (9) – najmniejszy patch", true);
            lvRow.Controls.Add(lblLevel);
            lvRow.Controls.Add(rbLv0); lvRow.Controls.Add(rbLv3); lvRow.Controls.Add(rbLv6); lvRow.Controls.Add(rbLv9);
            AddSpan(t, lvRow);
            FlowLayoutPanel secRow = HRow();
            lblSec = RowLabel("Kompresja wtórna:");
            rbSecDef = Rad("Domyślna", true);
            rbSecLzma = Rad("LZMA", false);
            rbSecDjw = Rad("DJW", false);
            rbSecNone = Rad("Wyłączona", false);
            secRow.Controls.Add(lblSec);
            secRow.Controls.Add(rbSecDef); secRow.Controls.Add(rbSecLzma); secRow.Controls.Add(rbSecDjw); secRow.Controls.Add(rbSecNone);
            AddSpan(t, secRow);
            lblComp = new Label();
            lblComp.AutoSize = true;
            lblComp.MaximumSize = new Size(700, 0);
            lblComp.Margin = new Padding(3, 2, 3, 4);
            muted.Add(lblComp);
            AddSpan(t, lblComp);

            FlowLayoutPanel opts = new FlowLayoutPanel();
            opts.FlowDirection = FlowDirection.TopDown;
            opts.AutoSize = true;
            opts.WrapContents = false;
            opts.Margin = new Padding(3, 8, 3, 3);
            cbIdentical = Chk("Dołącz pliki bez zmian (pełne kopie – wynik będzie kompletny)", false);
            cbRoot = Chk("Zapisz w patchu nazwę folderu ze zmianami (folder główny)", false);
            cbLayout = Chk("Zachowaj strukturę folderu zmodyfikowanego", true);
            cbSums = Chk("Dodatkowe sumy kontrolne w patchu (CRC-32, MD5, SHA-1 obok SHA-256)", true);
            cbExe = Chk("Utwórz też samodzielny plik .exe (patch wbudowany w program)", false);
            cbLockFast = Chk("Oryginał inny: porównuj szybko – tylko rozmiary plików (zamiast sum kontrolnych SHA-256)", false);
            opts.Controls.Add(cbIdentical);
            opts.Controls.Add(cbRoot);
            opts.Controls.Add(cbLayout);
            opts.Controls.Add(cbSums);
            opts.Controls.Add(cbExe);
            opts.Controls.Add(cbLockFast);
            AddSpan(t, opts);

            FlowLayoutPanel btns = new FlowLayoutPanel();
            btns.AutoSize = true;
            btns.Margin = new Padding(0, 10, 0, 6);
            bBuild = Btn("Buduj patch", true);
            bBuild.Width = 150; bBuild.Height = 38;
            bBuild.Click += delegate { StartBuild(); };
            bCancel = Btn("Anuluj", false);
            bCancel.Width = 80; bCancel.Height = 38; bCancel.Enabled = false;
            bCancel.Click += delegate { if (engine != null) engine.Cancel(); };
            bClear = Btn("Wyczyść wszystko", false);
            bClear.Width = 130; bClear.Height = 38;
            bClear.Click += delegate { ClearAll(); };
            bClose = Btn("Zamknij", false);
            bClose.Width = 90; bClose.Height = 38;
            bClose.Click += delegate { Close(); };
            btns.Controls.Add(bBuild);
            btns.Controls.Add(bCancel);
            btns.Controls.Add(bClear);
            btns.Controls.Add(bClose);
            AddSpan(t, btns);

            prog = new FlatProgress();
            prog.Dock = DockStyle.Top;
            prog.Margin = new Padding(3, 4, 3, 2);
            AddSpan(t, prog);
            lblStatus = new Label();
            lblStatus.AutoSize = true;
            lblStatus.Text = "Gotowy.";
            lblStatus.MaximumSize = new Size(700, 0);
            muted.Add(lblStatus);
            AddSpan(t, lblStatus);

            log = new TextBox();
            log.Multiline = true;
            log.ReadOnly = true;
            log.ScrollBars = ScrollBars.Vertical;
            log.BorderStyle = BorderStyle.FixedSingle;
            log.Font = new Font("Consolas", 9F);
            log.Dock = DockStyle.Fill;
            log.Margin = new Padding(3, 6, 3, 3);
            log.HandleCreated += delegate { SetLogTheme(); };
            t.RowStyles.Add(new RowStyle(SizeType.Percent, 100));
            t.RowCount = t.RowStyles.Count;
            t.Controls.Add(log, 0, t.RowCount - 1);
            t.SetColumnSpan(log, 2);

            ApplyTheme();
            UpdateEnabled();
            FormClosing += delegate(object s, FormClosingEventArgs ev)
            {
                if (worker != null && worker.IsAlive)
                {
                    if (MessageBox.Show("Trwa budowanie patcha. Przerwać i zamknąć okno?", Text, MessageBoxButtons.YesNo, MessageBoxIcon.Question) != DialogResult.Yes) { ev.Cancel = true; return; }
                    if (engine != null) engine.Cancel();
                }
            };
        }

        // ---- kontrolki ----

        static void AddSpan(TableLayoutPanel t, Control c)
        {
            t.RowStyles.Add(new RowStyle(SizeType.AutoSize));
            t.RowCount = t.RowStyles.Count;
            t.Controls.Add(c, 0, t.RowCount - 1);
            t.SetColumnSpan(c, 2);
        }

        static void AddRow(TableLayoutPanel t, Control box, Control btn)
        {
            t.RowStyles.Add(new RowStyle(SizeType.AutoSize));
            t.RowCount = t.RowStyles.Count;
            t.Controls.Add(box, 0, t.RowCount - 1);
            t.Controls.Add(btn, 1, t.RowCount - 1);
        }

        static Control Pair(Control a, Control b)
        {
            FlowLayoutPanel f = new FlowLayoutPanel();
            f.AutoSize = true;
            f.WrapContents = false;
            f.Margin = new Padding(0);
            f.Controls.Add(a);
            f.Controls.Add(b);
            return f;
        }

        static Label Heading(string text)
        {
            Label l = new Label();
            l.Text = text;
            l.AutoSize = true;
            l.Font = new Font("Segoe UI Semibold", 10F);
            l.Margin = new Padding(3, 10, 3, 3);
            return l;
        }

        static TextBox Box()
        {
            TextBox b = new TextBox();
            b.Dock = DockStyle.Fill;
            b.BorderStyle = BorderStyle.FixedSingle;
            b.Margin = new Padding(3, 3, 3, 3);
            return b;
        }

        static ThemedButton Btn(string text, bool primary)
        {
            ThemedButton b = new ThemedButton();
            b.Text = text;
            b.Primary = primary;
            b.Height = 28;
            b.Width = 100;
            b.Cursor = Cursors.Hand;
            return b;
        }

        static FlowLayoutPanel HRow()
        {
            FlowLayoutPanel f = new FlowLayoutPanel();
            f.FlowDirection = FlowDirection.LeftToRight;
            f.AutoSize = true;
            f.WrapContents = true;
            f.Margin = new Padding(3, 0, 3, 0);
            return f;
        }

        static Label RowLabel(string text)
        {
            Label l = new Label();
            l.Text = text;
            l.AutoSize = true;
            l.Margin = new Padding(3, 6, 8, 3);
            return l;
        }

        static ThemedRadio Rad(string text, bool on)
        {
            ThemedRadio r = new ThemedRadio();
            r.Text = text;
            r.AutoSize = true;
            r.Checked = on;
            r.Margin = new Padding(3, 3, 12, 3);
            return r;
        }

        /// <summary>Poziom kompresji xdelta wybrany w oknie (0 / 3 / 6 / 9).</summary>
        int SelectedLevel()
        {
            return rbLv0.Checked ? 0 : rbLv3.Checked ? 3 : rbLv6.Checked ? 6 : 9;
        }

        string SelectedSecondary()
        {
            return rbSecLzma.Checked ? "lzma" : rbSecDjw.Checked ? "djw" : rbSecNone.Checked ? "none" : "default";
        }

        static ThemedCheck Chk(string text, bool on)
        {
            ThemedCheck c = new ThemedCheck();
            c.Text = text;
            c.AutoSize = true;
            c.Checked = on;
            return c;
        }

        static void SetBox(TextBox b, bool enabled)
        {
            b.ReadOnly = !enabled;
            b.TabStop = enabled;
            b.BackColor = enabled ? Theme.Panel : Theme.PanelOff;
            b.ForeColor = enabled ? Theme.Fg : Theme.Disabled;
        }

        // ---- motyw ----

        protected override void OnHandleCreated(EventArgs e)
        {
            base.OnHandleCreated(e);
            ApplyTitleBar();
        }

        void ApplyTitleBar()
        {
            try
            {
                if (!IsHandleCreated) return;
                int v = Theme.Dark ? 1 : 0;
                if (DwmSetWindowAttribute(Handle, 20, ref v, 4) != 0) DwmSetWindowAttribute(Handle, 19, ref v, 4);
            }
            catch { }
        }

        void SetLogTheme()
        {
            try { if (log != null && log.IsHandleCreated) SetWindowTheme(log.Handle, Theme.Dark ? "DarkMode_Explorer" : "Explorer", null); }
            catch { }
        }

        void ApplyTheme()
        {
            SuspendLayout();
            BackColor = Theme.Bg;
            ForeColor = Theme.Fg;
            foreach (Control c in muted) c.ForeColor = Theme.Muted;
            log.BackColor = Theme.Panel;
            log.ForeColor = Theme.Fg;
            SetLogTheme();
            bTheme.Text = Theme.Dark ? "Motyw: ciemny" : "Motyw: jasny";
            UpdateEnabled();
            ResumeLayout(true);
            ApplyTitleBar();
            Invalidate(true);
            prog.Invalidate();
        }

        // ---- logika ----

        bool Busy { get { return worker != null && worker.IsAlive; } }

        static string Clean(string s) { return (s ?? "").Trim().Trim('"'); }

        void UpdateEnabled()
        {
            bool busy = Busy;
            bool solo = rbSolo.Checked;
            bool locked = rbLocked.Checked;
            if (locked && !wasLocked) { exeBefore = cbExe.Checked; cbExe.Checked = false; } // „oryginał inny” tworzy tylko .xdp – bez .exe
            else if (!locked && wasLocked) cbExe.Checked = exeBefore;
            wasLocked = locked;
            rbDelta.Enabled = rbSolo.Enabled = rbLocked.Enabled = !busy;
            SetBox(tbMod, !busy);
            bModDir.Enabled = bModFile.Enabled = !busy;
            SetBox(tbOrig, !busy && !solo);
            bOrigDir.Enabled = bOrigFile.Enabled = !busy && !solo;
            SetBox(tbOut, !busy);
            bOut.Enabled = !busy;
            SetBox(tbName, !busy);
            SetBox(tbDesc, !busy);
            cbIdentical.Enabled = !busy && !solo && !locked;
            cbLayout.Enabled = !busy && !solo && !locked;
            cbRoot.Enabled = cbSums.Enabled = !busy;
            cbExe.Enabled = !busy && !locked;
            cbLockFast.Enabled = !busy && locked;
            bool deltas = !solo && !locked; // kompresja wtórna xdelta dotyczy tylko delt (tryby z pełnymi kopiami używają deflate)
            rbLv0.Enabled = rbLv3.Enabled = rbLv6.Enabled = rbLv9.Enabled = !busy;
            rbSecDef.Enabled = rbSecLzma.Enabled = rbSecDjw.Enabled = rbSecNone.Enabled = !busy && deltas;
            lblComp.Text = deltas
                ? "Wyższy poziom = mniejszy patch (wolniej). LZMA zwykle zmniejsza deltę jeszcze bardziej; gdy xdelta3 jej nie zna, program użyje ustawienia domyślnego."
                : "Pełne kopie zmodyfikowanych plików są pakowane deflate (poziom „Brak (0)” = bez kompresji). Kompresja wtórna xdelta dotyczy tylko delt, więc w tym rodzaju patcha jest nieaktywna.";
            bBuild.Enabled = !busy;
            bCancel.Enabled = busy;
            bClear.Enabled = !busy;
            bClose.Enabled = true;
            bTheme.Enabled = true;
            lblOrigHead.Text = solo ? "2. Oryginał – niepotrzebny w tym trybie" : locked ? "2. Oryginał inny (dowolny plik, pliki albo folder – klucz do uruchomienia patcha)" : "2. Oryginał (folder albo pojedynczy plik – ten sam rodzaj co wyżej)";
            lblMode.Text = locked
                ? "Powstaje wyłącznie plik .xdp: pełne kopie zmodyfikowanych plików oraz opis oryginału wskazanego w kroku 2 – dowolnego pliku, wielu plików albo folderu (nie musi pasować do zmodyfikowanych). Przy stosowaniu patch uruchomi się dopiero po wskazaniu zgodnego oryginału (sumą SHA-256 albo rozmiarem)."
                : solo
                ? "Każdy plik trafi do patcha w całości (skompresowany). Patch NIE wymaga oryginalnych plików przy stosowaniu – wystarczy wskazać folder wyjściowy. Plik jest większy niż delta."
                : "Program znajdzie w oryginale odpowiedniki plików po nazwach i strukturze folderów i zapisze same różnice (delty). Przy stosowaniu potrzebne będą oryginalne pliki. Dwa pojedyncze pliki dowolnego typu też działają.";
            foreach (Control c in new Control[] { bModDir, bModFile, bOrigDir, bOrigFile, bOut, bBuild, bCancel, bClear, bClose, bTheme, rbDelta, rbSolo, rbLocked, cbIdentical, cbRoot, cbLayout, cbSums, cbExe, cbLockFast, rbLv0, rbLv3, rbLv6, rbLv9, rbSecDef, rbSecLzma, rbSecDjw, rbSecNone })
                c.Invalidate();
        }

        void PickFolder(TextBox target, string title)
        {
            string p = FolderPicker.Pick(this, title, target.Text);
            if (p != null) target.Text = p;
        }

        void PickFile(TextBox target, string title)
        {
            using (OpenFileDialog d = new OpenFileDialog())
            {
                d.Title = title;
                d.Filter = "Wszystkie pliki (*.*)|*.*";
                if (File.Exists(target.Text)) d.InitialDirectory = System.IO.Path.GetDirectoryName(target.Text);
                if (d.ShowDialog(this) == DialogResult.OK) target.Text = d.FileName;
            }
        }

        void PickOut()
        {
            using (SaveFileDialog d = new SaveFileDialog())
            {
                d.Title = "Zapisz patch jako…";
                d.Filter = "Patch XDelta (*.xdp)|*.xdp";
                d.DefaultExt = "xdp";
                d.AddExtension = true;
                d.OverwritePrompt = true;
                string cur = Clean(tbOut.Text);
                if (cur.Length > 0)
                {
                    try { d.InitialDirectory = System.IO.Path.GetDirectoryName(cur); d.FileName = System.IO.Path.GetFileName(cur); } catch { }
                }
                if (d.ShowDialog(this) == DialogResult.OK) tbOut.Text = d.FileName;
            }
        }

        /// <summary>Podpowiada plik wyjściowy: &lt;folder nadrzędny&gt;\&lt;nazwa&gt;.xdp, jeśli pole jest puste.</summary>
        void AutoOut()
        {
            string mod = Clean(tbMod.Text).TrimEnd('\\', '/');
            if (tbOut.Text.Length > 0 || mod.Length < 3) return;
            try
            {
                string name = System.IO.Path.GetFileName(mod);
                if (File.Exists(mod)) name = System.IO.Path.GetFileNameWithoutExtension(mod);
                if (name.Length == 0) return;
                string dir = System.IO.Path.GetDirectoryName(System.IO.Path.GetFullPath(mod));
                if (!string.IsNullOrEmpty(dir)) tbOut.Text = System.IO.Path.Combine(dir, name + ".xdp");
            }
            catch { }
        }

        void OnDrop(object sender, DragEventArgs e)
        {
            if (Busy) return;
            string[] paths = e.Data.GetData(DataFormats.FileDrop) as string[];
            if (paths == null) return;
            int n = 0;
            foreach (string p in paths)
            {
                if (!Directory.Exists(p) && !File.Exists(p)) continue;
                if (n == 0) { tbMod.Text = p; AutoOut(); }
                else if (n == 1 && !rbSolo.Checked) tbOrig.Text = p;
                n++;
            }
        }

        void ClearAll()
        {
            if (Busy) return;
            tbMod.Text = ""; tbOrig.Text = ""; tbOut.Text = ""; tbName.Text = ""; tbDesc.Text = "";
            log.Clear();
            prog.Value = 0;
            lblStatus.Text = "Gotowy.";
            rbDelta.Checked = true;
            cbIdentical.Checked = false; cbRoot.Checked = false; cbLayout.Checked = true; cbSums.Checked = true; cbExe.Checked = false; cbLockFast.Checked = false; exeBefore = false;
            rbLv9.Checked = true; rbSecDef.Checked = true;
            UpdateEnabled();
        }

        void Append(string level, string msg)
        {
            string prefix = level == "error" ? "[BŁĄD] " : level == "warn" ? "[!] " : level == "success" ? "[OK] " : "";
            log.AppendText(DateTime.Now.ToString("HH:mm:ss") + "  " + prefix + msg + "\r\n");
        }

        void UiPost(Action a)
        {
            try
            {
                if (IsDisposed || !IsHandleCreated) return;
                BeginInvoke(a);
            }
            catch (ObjectDisposedException) { }
            catch (InvalidOperationException) { }
        }

        void StartBuild()
        {
            string mod = Clean(tbMod.Text), orig = Clean(tbOrig.Text), outp = Clean(tbOut.Text);
            bool solo = rbSolo.Checked;
            if (mod.Length == 0 || (!File.Exists(mod) && !Directory.Exists(mod))) { MessageBox.Show(this, "Wskaż istniejący folder (albo plik) ze zmodyfikowanymi plikami.", Text, MessageBoxButtons.OK, MessageBoxIcon.Warning); return; }
            if (!solo && (orig.Length == 0 || (!File.Exists(orig) && !Directory.Exists(orig)))) { MessageBox.Show(this, "Wskaż oryginał (folder albo plik) – albo wybierz rodzaj „Tylko zmodyfikowane pliki”.", Text, MessageBoxButtons.OK, MessageBoxIcon.Warning); return; }
            if (outp.Length == 0) { MessageBox.Show(this, "Wskaż plik wyjściowy patcha (.xdp).", Text, MessageBoxButtons.OK, MessageBoxIcon.Warning); return; }
            if (!outp.EndsWith(".xdp", StringComparison.OrdinalIgnoreCase)) outp += ".xdp";
            tbOut.Text = outp;
            if (File.Exists(outp) && MessageBox.Show(this, "Plik już istnieje:\r\n" + outp + "\r\n\r\nNadpisać?", Text, MessageBoxButtons.YesNo, MessageBoxIcon.Question) != DialogResult.Yes) return;

            Engine.BuildOptions o = new Engine.BuildOptions();
            o.ModPath = mod;
            o.OrigPath = solo ? null : orig;
            o.OutFile = outp;
            o.Name = tbName.Text.Trim();
            o.Description = tbDesc.Text.Trim();
            o.Standalone = solo;
            o.IncludeIdentical = !solo && cbIdentical.Checked;
            o.IncludeRootFolder = cbRoot.Checked;
            o.KeepLayout = solo || rbLocked.Checked || cbLayout.Checked;
            o.MakeLocked = rbLocked.Checked;
            o.LockMethod = cbLockFast.Checked ? "size" : "sha256";
            o.MakeExe = cbExe.Checked && !rbLocked.Checked; // „oryginał inny” = tylko .xdp
            o.Level = SelectedLevel();
            o.Secondary = (solo || rbLocked.Checked) ? "default" : SelectedSecondary();
            if (!cbSums.Checked) o.Extra = new List<string>();

            log.Clear();
            prog.Value = 0;
            engine = new Engine();
            Engine eng = engine;
            eng.Log = delegate(string lvl, string msg) { UiPost(delegate { Append(lvl, msg); }); };
            eng.Progress = delegate(double v, string label) { UiPost(delegate { prog.Value = v; lblStatus.Text = label; }); };
            worker = new Thread(delegate()
            {
                Engine.BuildResult r = null;
                string error = null;
                bool cancelled = false;
                try { r = eng.Build(o); }
                catch (CancelException) { cancelled = true; }
                catch (Exception ex) { error = ex.Message; }
                UiPost(delegate { Finished(r, error, cancelled); });
            });
            worker.IsBackground = true;
            worker.SetApartmentState(ApartmentState.MTA);
            worker.Start();
            UpdateEnabled();
        }

        static string LockLabel(string m) { return Engine.LockMethodLabel(m); }

        void Finished(Engine.BuildResult r, string error, bool cancelled)
        {
            worker = null;
            UpdateEnabled();
            if (cancelled) { Append("warn", "Operacja została anulowana."); lblStatus.Text = "Anulowano."; return; }
            if (error != null)
            {
                Append("error", error);
                lblStatus.Text = "Błąd.";
                MessageBox.Show(this, error, Text, MessageBoxButtons.OK, MessageBoxIcon.Error);
                return;
            }
            LastPatch = r.OutFile;
            lblStatus.Text = "Patch zbudowany.";
            string msg = "Patch zapisany:\r\n" + r.OutFile + " (" + FormatSize(r.PatchSize) + ")\r\n\r\n"
                + "Delty xdelta: " + r.Delta + "\r\nPełne kopie (nowe / pełne): " + r.Added + "\r\nPliki bez zmian: " + r.Identical + (r.IdenticalIncluded > 0 ? " (dołączono " + r.IdenticalIncluded + ")" : " (pominięto)") + "\r\n\r\n"
                + (r.Locked ? "Patch uruchomi się TYLKO z wskazanym oryginałem (" + r.LockCount + " plik(ów), " + LockLabel(r.LockMethod) + "). Powstał plik .xdp."
                    : r.Delta > 0 ? "Przy stosowaniu WYMAGA oryginalnych plików." : "Przy stosowaniu NIE wymaga oryginalnych plików.");
            if (r.ExeFile != null) msg += "\r\n\r\nSamodzielny patcher:\r\n" + r.ExeFile;
            if (r.ExeError != null) msg += "\r\n\r\nNie utworzono .exe: " + r.ExeError;
            if (r.PatchHashes != null && r.PatchHashes.ContainsKey("sha256")) msg += "\r\n\r\nSHA-256: " + r.PatchHashes["sha256"];
            MessageBox.Show(this, msg, "Patch zbudowany", MessageBoxButtons.OK, MessageBoxIcon.Information);
            try { Process.Start("explorer.exe", "/select,\"" + r.OutFile + "\""); } catch { }
        }

        static string FormatSize(long n)
        {
            string[] u = new string[] { "B", "KB", "MB", "GB", "TB" };
            double v = n;
            int i = 0;
            while (v >= 1024 && i < u.Length - 1) { v /= 1024; i++; }
            return (i == 0 ? v.ToString("0") : v.ToString("0.##")) + " " + u[i];
        }
    }
#endif

    static class Program
    {
        [DllImport("user32.dll")]
        static extern bool SetProcessDPIAware();

        [STAThread]
        static void Main(string[] args)
        {
            try { SetProcessDPIAware(); } catch { }
            Application.EnableVisualStyles();
            Application.SetCompatibleTextRenderingDefault(false);
            string patch = null;
            string embedded = null;
            // samodzielny patcher: ten plik .exe ma dopisany patch (stopka XDPEXE01) → praca w trybie „wbudowanym”.
            // Patch jest czytany bezpośrednio z własnego pliku (okno [stubLen, stubLen+payloadLen)) – NIC nie trafia do %TEMP%.
            try
            {
                string self = Application.ExecutablePath;
                long stubLen, payloadLen;
                if (Engine.ReadFooter(self, out stubLen, out payloadLen)) embedded = self; // XDPEXE01 albo XDPEXE03 (plik wykonawczy z opisem oryginału)
            }
            catch (Exception ex)
            {
                MessageBox.Show("Nie udało się odczytać wbudowanego patcha: " + ex.Message, "XDelta Patcher", MessageBoxButtons.OK, MessageBoxIcon.Error);
            }
            if (embedded == null && args.Length > 0 && File.Exists(args[0])) patch = args[0];
            Application.Run(new MainForm(patch, embedded));
        }
    }
}
