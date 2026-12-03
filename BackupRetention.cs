using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Text.RegularExpressions;

internal static class BackupRetention
{
    private static readonly Regex TransactionName = new Regex(
        @"^(\d{8}-\d{6})-(?:(?:adaptive(?:-restore)?|restore)-)?[a-f0-9]{8}$",
        RegexOptions.IgnoreCase | RegexOptions.CultureInvariant);
    private static readonly Regex ProfileName = new Regex(
        @"^(pcconfig|qualityconfig|optconfig)\.(\d{8}-\d{6}(?:-\d{7}-[a-f0-9]{32})?)\.bak$",
        RegexOptions.IgnoreCase | RegexOptions.CultureInvariant);
    private static readonly Regex RestoreConfigName = new Regex(@"^qualityconfig-[a-f0-9]{32}\.before-restore$",
        RegexOptions.IgnoreCase | RegexOptions.CultureInvariant);
    private static readonly HashSet<string> NativeBackupFiles = new HashSet<string>(StringComparer.OrdinalIgnoreCase) {
        "adaptive-journal.json", "journal.json", "script.py314.lc.npk.before", "script.py3.npk.before",
        "script.py314.lc.npk.original", "script.py314.lc.npk.before-restore", "script.py3.npk.before-restore",
        "original-0.bin", "original-1.bin", "qualityconfig.before"
    };

    private static bool PlainDirectory(string path)
    {
        for (DirectoryInfo dir = new DirectoryInfo(path); dir != null; dir = dir.Parent)
            if (!dir.Exists || (dir.Attributes & FileAttributes.ReparsePoint) != 0) return false;
        return true;
    }

    internal static string AfterNativeCommit(string gameRoot, string currentBackup)
    {
        try
        {
            DirectoryInfo current = new DirectoryInfo(currentBackup);
            Match currentMatch = TransactionName.Match(current.Name);
            if (!currentMatch.Success || !PlainDirectory(current.FullName)) return "";
            int removed = 0;
            foreach (DirectoryInfo candidate in current.Parent.EnumerateDirectories())
            {
                Match match = TransactionName.Match(candidate.Name);
                if (!match.Success || String.CompareOrdinal(match.Groups[1].Value, currentMatch.Groups[1].Value) > 0 ||
                    String.Equals(candidate.FullName, current.FullName, StringComparison.OrdinalIgnoreCase) ||
                    (candidate.Attributes & FileAttributes.ReparsePoint) != 0) continue;
                FileSystemInfo[] entries = candidate.GetFileSystemInfos();
                if (entries.Any(x => !(x is FileInfo) || (!NativeBackupFiles.Contains(x.Name) && !RestoreConfigName.IsMatch(x.Name)) ||
                    (x.Attributes & FileAttributes.ReparsePoint) != 0)) continue;
                FileSystemInfo journal = entries.FirstOrDefault(x => x.Name == "adaptive-journal.json") ??
                    entries.FirstOrDefault(x => x.Name == "journal.json");
                if (journal == null || ((FileInfo)journal).Length > 65536) continue;
                var record = NativeFpsTool.Json.Deserialize<Dictionary<string, object>>(File.ReadAllText(journal.FullName));
                object owner, state;
                if (record == null || !record.TryGetValue("root", out owner) || !record.TryGetValue("state", out state) ||
                    !String.Equals(owner as string, gameRoot, StringComparison.OrdinalIgnoreCase) ||
                    !new[] {"installed", "restored", "rolled-back"}.Contains(state as string)) continue;
                // Only remove the files this launcher wrote. A directory inserted
                // or populated concurrently cannot be removed by this operation.
                foreach (FileSystemInfo file in entries.Where(x => x != journal)) file.Delete();
                journal.Delete();
                candidate.Delete(false);
                removed++;
            }
            return removed > 0 ? " 已删除 " + removed.ToString(CultureInfo.InvariantCulture) + " 份较早的帧率备份。" : "";
        }
        catch (Exception ex)
        {
            // Retention follows commit. A locked older file cannot roll back
            // a successful package update or remove the current recovery point.
            return " 最新备份已保留，部分旧备份未能清理：" + ex.Message;
        }
    }

    internal static void AfterProfileWrite(string directory, params string[] keep)
    {
        if (!PlainDirectory(directory)) return;
        var retiredJournals = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        foreach (string current in keep.Where(x => !String.IsNullOrEmpty(x)))
        {
            FileInfo retained = new FileInfo(current);
            Match currentMatch = ProfileName.Match(retained.Name);
            if (!currentMatch.Success || !retained.Exists || retained.Length == 0 ||
                (retained.Attributes & FileAttributes.ReparsePoint) != 0 ||
                !String.Equals(retained.DirectoryName, directory, StringComparison.OrdinalIgnoreCase)) continue;
            string kind = currentMatch.Groups[1].Value;
            string currentId = currentMatch.Groups[2].Value;
            foreach (FileInfo file in retained.Directory.EnumerateFiles(kind + ".*.bak"))
            {
                Match match = ProfileName.Match(file.Name);
                if (!match.Success || (file.Attributes & FileAttributes.ReparsePoint) != 0 ||
                    String.CompareOrdinal(match.Groups[2].Value, currentId) >= 0) continue;
                string id = match.Groups[2].Value;
                var journal = new FileInfo(Path.Combine(directory, "super-extreme-" + id + ".json"));
                if (journal.Exists)
                {
                    if ((journal.Attributes & FileAttributes.ReparsePoint) != 0 || journal.Length > 65536) continue;
                    var record = NativeFpsTool.Json.Deserialize<Dictionary<string, object>>(File.ReadAllText(journal.FullName));
                    object state;
                    if (record == null || !record.TryGetValue("state", out state) ||
                        !new[] {"committed", "rolled-back"}.Contains(state as string)) continue;
                    retiredJournals.Add(id);
                }
                file.Delete();
            }
        }
        foreach (string id in retiredJournals)
            if (!new[] { "pcconfig", "qualityconfig", "optconfig" }.Any(kind =>
                File.Exists(Path.Combine(directory, kind + "." + id + ".bak"))))
                File.Delete(Path.Combine(directory, "super-extreme-" + id + ".json"));
    }

    internal static int AfterLegacyCommit(string verifiedBaseline, string directory)
    {
        if (String.IsNullOrEmpty(verifiedBaseline) || !Directory.Exists(directory) || !PlainDirectory(directory)) return 0;
        var retained = new FileInfo(verifiedBaseline);
        if (!retained.Exists || (retained.Attributes & FileAttributes.ReparsePoint) != 0 ||
            !String.Equals(retained.Directory.Parent.FullName, directory, StringComparison.OrdinalIgnoreCase)) return 0;
        var profile = new Regex(@"^(fever|netease)-([a-f0-9]{16})$", RegexOptions.IgnoreCase);
        if (!profile.IsMatch(retained.Directory.Name)) return 0;
        int removed = 0;
        foreach (DirectoryInfo candidate in new DirectoryInfo(directory).EnumerateDirectories())
        {
            Match match = profile.Match(candidate.Name);
            if (!match.Success || (candidate.Attributes & FileAttributes.ReparsePoint) != 0 ||
                String.Equals(candidate.FullName, retained.DirectoryName, StringComparison.OrdinalIgnoreCase)) continue;
            FileSystemInfo[] entries = candidate.GetFileSystemInfos();
            string expected = "script.py314.lc.npk.official-original-" + match.Groups[2].Value + ".bak";
            if (entries.Length != 1 || !(entries[0] is FileInfo) || (entries[0].Attributes & FileAttributes.ReparsePoint) != 0 ||
                !String.Equals(entries[0].Name, expected, StringComparison.OrdinalIgnoreCase)) continue;
            entries[0].Delete();
            candidate.Delete(false);
            removed++;
        }
        return removed;
    }
}
