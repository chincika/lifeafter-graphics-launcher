using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Security.Cryptography;
using System.Text;
using System.Threading;

internal sealed partial class NativeFpsTool
{
    private const int AdaptiveLegacyFunctions = 4, AdaptiveCurrentFunctions = 5, AdaptiveBrokenCurrentFunctions = 6, AdaptiveIdleFrameFunctions = 7;
    internal const int IdleFrameIndex = 11;
    private static readonly Version IdleFrameGameVersion = new Version(0, 261202161, 3);
    private const string AdaptiveTableHash = "A6B05CC791E7C27EA0267CF321D9AAA8E08294F15429DE8C79E75359F7E21CD1";
    private static readonly string[,] AdaptiveRawHashes = {
        {"D7A7C7A4DB42C83483C1D5B5D191C5D0D2F21C68E9A1EA7A7FB13175E7BFCCD5", "0512E447D80DEF34A1F5EF5BF92D8F52087989ED3B12BDFA4A64DCBF396D79EB"},
        {"77517C61E84E111642A3DB0B49DDD804B886F65E40F77A9DEC28250A8076DCFB", "F3518D8E068F6754A634D795A27FAFBA9BC0D9DC700D7A1B7DB1E005E524C243"},
        {"6A39CF2B3BA2AF42A9A6F65F7273AE3C1D2E08477B3B3342A263C7D88D997C65", "AC3B9B6991B9794A5258B10237FD41CDF865678015EACABCE5A4D27985C2D805"},
        {"FF8DBF3EF199293EEA064E7B573142E95D73B461963CB4E1407F14FD1F270F3A", "2DA2233EC6C1EEC86E1619628207BEC0894DB5894A3BEC35CFCFDE138D4CFCE7"},
        // Locally observed Fever 2026-11-06 modules, reviewed as a distinct
        // profile; complete-module hashes prevent silently trusting unknown builds.
        {"FE68137E5BF730724F4CB8D52AB084C9ED692C43D6B381F893EFDE9EAF7A4945", "C189BE2D161A6FBB5ECC6D67FCCD7036D02F4C5FFF24509C7BE5E078CAA881CD"},
        {"9B2E042D3918EA575CB611EC57FD20D3137FA58F47DB9D04D3C092AC2B9E4632", "6E30FA5AF3437262A462AC1CE8CFAD19E0D026720F1D82C61F6691C186CF5BE1"},
        // Locally observed Fever 2026-11-19 modules; full hashes remain an
        // intentional gate until official update provenance can be verified.
        {"2A660AD3FB4447A49A40FB9E49DB484B00E81FBAFEC9B6F0F3BE11CF211D5087", "4A3A206EFD4633C1D6BE4C3FB34C2740C957A5729CEEF78B6B8ED09411115A60"},
        {"F5198B37701CBA1064F73D9117CCC5D53A7A9AE1C65989A7845A5884C8BBF11B", "EB58B5F285F429E95FD8389E1A5A6B0830853D0E16C552E51B5E6E704CA45BD5"}
    };

    private sealed class AdaptiveRecord
    {
        internal long Offset;
        internal int Length, RawLength;
        internal uint Checksum1, Checksum2, Compression;
    }
    private sealed class AdaptiveTemplate
    {
        internal string Name;
        internal byte[] Original, Patched;
        internal int OriginalLine, PatchedLine;
        internal int OriginalLineTableEnd, PatchedPadding;
        internal bool Edited;
    }
    private sealed class AdaptiveModule
    {
        internal string Name;
        internal AdaptiveRecord Record;
        internal byte[] Slot, Raw, PatchedRaw;
        internal bool December17, SortedPanel;
        internal int Profile, State; // 0 original, 1 native, 2 legacy, 3 prototype, -1 unknown
    }
    private sealed class AdaptiveFiles : IDisposable
    {
        internal FileStream Lc, BasePackage, Source, Overlay;
        internal string StagePath;
        internal bool FullTarget, Shadowed, FixedDelta;
        internal readonly List<FileStream> Tables = new List<FileStream>();
        internal string[] TablePaths;
        internal bool[] TableExists;
        internal DateTime LcWriteTime;
        internal FileStream Version;
        public void Dispose()
        {
            if (Version != null) Version.Dispose();
            foreach (FileStream f in Tables) f.Dispose();
            if (Lc != null) Lc.Dispose();
            if (Source != null) Source.Dispose();
            if (Overlay != null) Overlay.Dispose();
            if (StagePath != null) try { File.Delete(StagePath); } catch (IOException) { }
        }
    }
    private sealed class AdaptiveRecovery
    {
        internal string Directory, State;
        internal byte[][] Original;
        internal bool FollowsUpdates, Relocated, MediaChanged;
    }
    private sealed class AdaptiveJournalCandidate
    {
        internal string Directory, Created, State, Operation;
    }

    private static uint AdaptiveUInt(byte[] b, int offset)
    {
        if (offset < 0 || offset > b.Length - 4) throw new InvalidDataException("NXPK 字段越界。");
        return BitConverter.ToUInt32(b, offset);
    }

    private static Dictionary<string, AdaptiveRecord> AdaptiveIndex(FileStream f, bool modules, bool basePackage = false, bool allowMissing = false)
    {
        if (f.Length < 1024 * 1024 || f.Length > UInt32.MaxValue) throw new InvalidDataException("NPK 文件大小异常。");
        byte[] header = LifeAfterPresetLauncher.FpsDecryptAesEcb(ReadAt(f, 0, 32));
        if (Encoding.ASCII.GetString(header, 8, 4) != "NXPK" || AdaptiveUInt(header, 12) != 3)
            throw new InvalidDataException("只支持已审查的 NXPK v3 格式。");
        long indexOffset = AdaptiveUInt(header, 16);
        long count = AdaptiveUInt(header, 20);
        long size = checked(count * 48L);
        if (count < 1 || count > 500000 || indexOffset < 32 || (basePackage ? indexOffset + size > f.Length : indexOffset + size != f.Length) || size > Int32.MaxValue)
            throw new InvalidDataException("NXPK 索引边界异常。");
        byte[] index = LifeAfterPresetLauncher.FpsDecryptAesEcb(ReadAt(f, indexOffset, (int)size));
        Dictionary<string, AdaptiveRecord> result = new Dictionary<string, AdaptiveRecord>();
        for (int pos = 0; pos < index.Length; pos += 48)
        {
            uint id = AdaptiveUInt(index, pos), sub = AdaptiveUInt(index, pos + 4);
            string name = modules && id == 4238962030U && sub == 3758457633U ? "manager" :
                modules && id == 3833001992U && sub == 1994708130U ? "panel" :
                !modules && id == 434151284U && sub == 1857827987U ? "table" : null;
            if (name == null) continue;
            if (result.ContainsKey(name)) throw new InvalidDataException("NXPK 中存在重复的 " + name + " 记录。");
            AdaptiveRecord rec = new AdaptiveRecord {
                Offset = AdaptiveUInt(index, pos + 8),
                Length = checked((int)AdaptiveUInt(index, pos + 12)),
                RawLength = checked((int)AdaptiveUInt(index, pos + 16)),
                Checksum1 = AdaptiveUInt(index, pos + 20), Checksum2 = AdaptiveUInt(index, pos + 24),
                Compression = AdaptiveUInt(index, pos + 28)
            };
            for (int i = 32; i < 48; i += 4)
                if (AdaptiveUInt(index, pos + i) != 0) throw new InvalidDataException("NXPK 目标记录保留字段发生变化。");
            if (rec.Offset < 32 || rec.Length <= 0 || rec.Offset + rec.Length > indexOffset)
                throw new InvalidDataException("NXPK 目标记录边界异常。");
            result.Add(name, rec);
        }
        if (modules && !(allowMissing && result.Count == 0) && (!result.ContainsKey("manager") || !result.ContainsKey("panel")))
            throw new InvalidDataException("缺少帧率模块记录。");
        // No other indexed record may alias a target's writable byte range.
        foreach (AdaptiveRecord target in result.Values)
        {
            int overlaps = 0;
            for (int pos = 0; pos < index.Length; pos += 48)
            {
                long start = AdaptiveUInt(index, pos + 8), length = AdaptiveUInt(index, pos + 12);
                if (length > 0 && start < target.Offset + target.Length && target.Offset < start + length) overlaps++;
            }
            if (overlaps != 1) throw new InvalidDataException("NXPK 目标记录与其他记录重叠。");
        }
        return result;
    }

    private static AdaptiveFiles AdaptiveOpen(string root, bool write, bool exclusiveRead = false, bool restoring = false)
    {
        AdaptiveFiles files = new AdaptiveFiles();
        try
        {
            FileShare share = write || exclusiveRead ? FileShare.None : FileShare.ReadWrite;
            string docs = Path.Combine(root, "Documents");
            bool combined = !File.Exists(Path.Combine(docs, FileNames[0])) && !File.Exists(Path.Combine(root, FileNames[0]));
            files.Lc = new FileStream(Path.Combine(docs, FileNames[1]), FileMode.Open,
                write && !combined ? FileAccess.ReadWrite : FileAccess.Read, write && combined ? FileShare.None : share);
            files.LcWriteTime = File.GetLastWriteTimeUtc(files.Lc.Name);
            files.TablePaths = new[] {Path.Combine(docs, FileNames[0]), Path.Combine(root, FileNames[0])};
            files.TableExists = files.TablePaths.Select(File.Exists).ToArray();
            foreach (string p in files.TablePaths)
                if (File.Exists(p)) files.Tables.Add(new FileStream(p, FileMode.Open, FileAccess.Read, share));
            string version = Path.Combine(docs, "update.ini");
            if (File.Exists(version)) files.Version = new FileStream(version, FileMode.Open, FileAccess.Read, share);
            if (combined)
            {
                string path = Path.Combine(root, FileNames[1]);
                if (write && (File.GetAttributes(path) & FileAttributes.ReparsePoint) != 0)
                    throw new IOException("完整包为重解析点，拒绝替换。");
                files.BasePackage = new FileStream(path, FileMode.Open, FileAccess.Read, write || exclusiveRead ? FileShare.None : FileShare.Read);
                files.Tables.Add(files.BasePackage);
                var delta = AdaptiveIndex(files.Lc, true, false, true);
                bool hasTable = AdaptiveIndex(files.Lc, false).Count != 0;
                // Only the reviewed complete archive may be a new target. A
                // legacy v5 delta still takes its original recovery path.
                var full = AdaptiveModules(files.BasePackage, true);
                bool patched = full.Any(m => m.State == 1);
                if (patched || delta.Count == 0)
                {
                    if (files.BasePackage.Length != 476413372L ||
                        !full.All(m => m.December17) || !AdaptiveProfilesMatch(full) ||
                        full[0].Record.Offset != 395346720 || full[0].Record.Length != 112811 ||
                        full[1].Record.Offset != 423363816 || full[1].Record.Length != 164405 ||
                        (!patched && (!AdaptiveCanInstallIdleFrame(AdaptiveGameVersion(files.Version), full) ||
                            !full.All(m => m.State == 0) ||
                            Hash(full[0].Slot) != "74E8D24B98CFC50D12211A48D71EFBFABFD99281369C3F859645DB3202EE3528" ||
                            Hash(full[1].Slot) != "310C3A0D9FC96EA1B16F160B0378A0C00B335F894EBAB00A0A443368772DE8A8")))
                        throw new InvalidDataException("完整包帧率模块与已确认的版本不匹配。");
                    files.FullTarget = true;
                    files.Shadowed = delta.Count != 0 || hasTable ||
                        !new Version(0, 261215214, 7).Equals(AdaptiveGameVersion(files.Version));
                    if (files.Shadowed && (!patched || (write && !restoring)))
                        throw new InvalidDataException("版本或增量覆盖已变化，禁止启用。");
                    files.Overlay = files.Lc;
                    files.Lc = files.BasePackage;
                }
                else
                {
                    // This release ships both records in Documents. Never insert
                    // records into a delta that lacks them (revision 5).
                    files.FixedDelta = !hasTable && IsReviewedDelta(files);
                    if (write && !restoring && !files.FixedDelta) throw new InvalidDataException(CombinedNotice);
                    if (write && (File.GetAttributes(files.Lc.Name) & FileAttributes.ReparsePoint) != 0)
                        throw new IOException("增量包为重解析点，拒绝替换。");
                }
                if (write)
                {
                    AdaptiveEnsureUpdateFinished(root, files);
                    AdaptiveCheckSpace(Path.GetDirectoryName(files.Lc.Name), files.Lc.Length);
                    StageArchive(files);
                }
            }
            return files;
        }
        catch { files.Dispose(); throw; }
    }

    private static bool IsReviewedDelta(AdaptiveFiles files)
    {
        if (!new Version(0, 261223233, 0).Equals(AdaptiveGameVersion(files.Version)) ||
            files.Lc.Length != 121647896L) return false;
        AdaptiveModule[] pair = AdaptiveModules(files.Lc);
        if (pair[0].Record.Offset != 43884224 || pair[0].Record.Length != 113542 ||
            pair[1].Record.Offset != 48865308 || pair[1].Record.Length != 164550 ||
            !pair.All(m => m.December17) || !AdaptiveProfilesMatch(pair)) return false;
        // Installed slots are checked against the original transaction by
        // AdaptiveFindRecovery before they can be used or restored.
        if (AdaptiveIdleFrameInstalled(pair) && pair[1].SortedPanel) return true;
        return pair.All(m => m.State == 0 && m.Profile == AdaptiveCurrentFunctions) &&
            Hash(pair[0].Slot) == "BF5697B23C285E1727656CB8B29AA6AF117C6E43E0202219AF716BF39DC606E9" &&
            Hash(pair[1].Slot) == "7758D6D5ACAF34E2174FFAC367057C03A9267466A81C5EFD221D98EA1552AF05";
    }

    // The updater rebuilds a resized delta. Never synthesize missing records.
    // Preserve the active archive until the staged image has passed readback.
    private const string CombinedNotice = "此版游戏启动时会重建增量包，已暂停新增帧率档位。可正常使用官方帧率。";
    private static void StageArchive(AdaptiveFiles files)
    {
        FileStream source = files.Lc;
        string path = source.Name + "." + Guid.NewGuid().ToString("N") + ".stage";
        FileStream stage = new FileStream(path, FileMode.CreateNew, FileAccess.ReadWrite, FileShare.None);
        files.Source = source;
        files.Lc = stage;
        files.StagePath = path;
        source.Position = 0;
        source.CopyTo(stage);
    }

    private static void RestoreDelta(AdaptiveFiles files, AdaptiveRecovery recovery)
    {
        string directory = recovery.Directory;
        var journal = Json.Deserialize<Dictionary<string, object>>(File.ReadAllText(Path.Combine(directory, "adaptive-journal.json"), Encoding.UTF8));
        object original;
        if (!journal.TryGetValue("deltaOriginal", out original))
        {
            if ((files.FullTarget || files.FixedDelta) && recovery.MediaChanged &&
                (string)journal["archiveTarget"] == (files.FullTarget ? "base-lc" : "documents-lc"))
            {
                // Check every restored FPS byte too. Only replay verified media differences in memory.
                using (FileStream before = File.OpenRead(Path.Combine(directory, "script.py314.lc.npk.before")))
                {
                    if (!AdaptiveMediaMatches(files.Lc, before, new AdaptiveModule[0], (string)journal["beforeSha256"]))
                        throw new InvalidDataException("恢复后包体与媒体补丁记录不符。");
                }
                return;
            }
            if ((files.FullTarget || files.FixedDelta) && (!journal.ContainsKey("archiveTarget") ||
                (string)journal["archiveTarget"] != (files.FullTarget ? "base-lc" : "documents-lc") || AdaptiveStreamHash(files.Lc) != (string)journal["beforeSha256"]))
                throw new InvalidDataException("包体与启用前的恢复点不符。");
            return;
        }
        if (files.FullTarget || files.FixedDelta || files.Source == null || recovery.Relocated)
            throw new InvalidDataException("增量包布局已变化，无法覆盖新内容。");
        using (FileStream backup = File.OpenRead(Path.Combine(directory, "original-delta.npk")))
        {
            if (AdaptiveStreamHash(backup) != (string)original || AdaptiveIndex(backup, true, false, true).Count != 0)
                throw new InvalidDataException("增量包恢复备份不匹配。");
            files.Lc.Position = backup.Position = 0;
            backup.CopyTo(files.Lc);
            files.Lc.SetLength(backup.Length);
            files.Lc.Flush(true);
            if (AdaptiveStreamHash(files.Lc) != (string)original)
                throw new IOException("增量包恢复校验失败。");
        }
    }

    private static void CommitArchive(string root, AdaptiveFiles files)
    {
        if (files.Source == null) return;
        files.Lc.Flush(true);
        AdaptiveEnsureUpdateFinished(root, files);
        string target = files.Source.Name;
        if ((files.FullTarget || files.FixedDelta) && files.Lc.Length != files.Source.Length)
            throw new InvalidDataException("包体尺寸变化，已取消操作。");
        string prior = files.StagePath + ".prior";
        string expected = AdaptiveStreamHash(files.Source);
        files.Lc.Dispose();
        files.Source.Dispose();
        EnsureStopped();
        File.Replace(files.StagePath, target, prior);
        try
        {
            if (FileHash(prior) != expected)
                throw new IOException("提交期间包体发生变化，已取消操作。");
        }
        catch
        {
            File.Replace(prior, target, files.StagePath);
            throw;
        }
        files.StagePath = null;
        try { File.Delete(prior); } catch (IOException) { }
    }

    private static void AdaptiveVerifyTable(AdaptiveFiles files)
    {
        int matches = 0;
        if (files.BasePackage != null && !files.FullTarget && AdaptiveIndex(files.Lc, false).Count != 0)
            throw new InvalidDataException("增量包已覆盖帧率表，需重新确认。");
        foreach (FileStream f in files.Tables)
        {
            Dictionary<string, AdaptiveRecord> records = AdaptiveIndex(f, false, f == files.BasePackage);
            AdaptiveRecord r;
            if (!records.TryGetValue("table", out r)) continue;
            matches++;
            if (r.Compression != 0 || r.Length != 640 || r.RawLength != 640 ||
                Hash(ReadAt(f, r.Offset, r.Length)) != (f == files.BasePackage ? "AD8973F24FC7909A60F60DDEA4E80BFA067C4E031E26C7EAFEBB253006BA318D" : AdaptiveTableHash))
                throw new InvalidDataException("帧率表内容或索引已变化，无法确认新增索引 7–10 未被占用。");
        }
        if (matches == 0) throw new InvalidDataException("未找到已审查的帧率表，无法确认游戏实际加载路径。");
    }

    private static List<AdaptiveTemplate> AdaptiveTemplates(string module, int profile, bool december17 = false, bool sortedPanel = false)
    {
        object document = Json.DeserializeObject(Encoding.UTF8.GetString(Resource("adaptive-contract.json")));
        Dictionary<string, object> root = (Dictionary<string, object>)document;
        if (Convert.ToInt32(root["version"], CultureInfo.InvariantCulture) != 1)
            throw new InvalidDataException("适配契约版本异常。");
        string section = profile == AdaptiveCurrentFunctions ? "currentModules" :
            profile == AdaptiveBrokenCurrentFunctions ? "previousCurrentModules" :
            profile == AdaptiveIdleFrameFunctions ? "idleFrameModules" : "modules";
        Dictionary<string, object> modules = (Dictionary<string, object>)root[section];
        object[] values = (object[])modules[module];
        List<AdaptiveTemplate> result = new List<AdaptiveTemplate>();
        int overrides = 0;
        foreach (object value in values)
        {
            Dictionary<string, object> item = (Dictionary<string, object>)value;
            if ((profile == 2 || profile == 3) && module == "manager" && (string)item["name"] == "SettingManager.adjust_fps_and_apply_frame_prediction")
            {
                item = (Dictionary<string, object>)root["prediction20261106"];
                if ((string)item["name"] != "SettingManager.adjust_fps_and_apply_frame_prediction")
                    throw new InvalidDataException("新版帧预测契约异常。");
                overrides++;
            }
            else if (profile == 3 && module == "manager" && (string)item["name"] == "SettingManager.init_preset_render_qualities")
            {
                item = (Dictionary<string, object>)root["startup20261119"];
                if ((string)item["name"] != "SettingManager.init_preset_render_qualities")
                    throw new InvalidDataException("新版初始化契约异常。");
                overrides++;
            }
            result.Add(AdaptiveReadTemplate(item));
        }
        int expectedOverrides = module == "manager" ? (profile == 3 ? 2 : profile == 2 ? 1 : 0) : 0;
        int expectedCount = profile == AdaptiveCurrentFunctions || profile == AdaptiveBrokenCurrentFunctions || profile == AdaptiveIdleFrameFunctions
            ? (module == "manager" ? 9 : 4) : (module == "manager" ? 6 : 3);
        if (result.Count != expectedCount || overrides != expectedOverrides) throw new InvalidDataException("适配契约不完整。");
        if (profile == AdaptiveLegacyFunctions && module == "manager")
            result.Add(AdaptiveReadTemplate((Dictionary<string, object>)root["prediction20261106"]));
        if (december17)
        {
            if (profile != AdaptiveCurrentFunctions && profile != AdaptiveIdleFrameFunctions)
                throw new InvalidDataException("不支持的帧率契约组合。");
            var updates = (Dictionary<string, object>)root["dec17"];
            string key = module == "manager" ? "prediction" : profile == AdaptiveIdleFrameFunctions ? "idlePanel" : "panel";
            var revised = AdaptiveReadTemplate((Dictionary<string, object>)updates[key]);
            int index = result.FindIndex(t => t.Name == revised.Name);
            if (index < 0 || revised.Edited != result[index].Edited) throw new InvalidDataException("帧率契约字段异常。");
            result[index] = revised;
        }
        if (sortedPanel)
        {
            if (module != "panel" || profile != AdaptiveIdleFrameFunctions)
                throw new InvalidDataException("帧率排序契约不适用。");
            int index = result.FindIndex(t => t.Name == "PanelSetting.get_frame_conf");
            var revised = AdaptiveReadTemplate((Dictionary<string, object>)root[december17 ? "sortedPanel" : "sortedPanelLegacy"]);
            if (index < 0 || !revised.Edited || revised.Name != result[index].Name ||
                !revised.Original.SequenceEqual(result[index].Original))
                throw new InvalidDataException("帧率排序契约与原版不一致。");
            result[index] = revised;
        }
        return result;
    }

    private static AdaptiveTemplate AdaptiveReadTemplate(Dictionary<string, object> item)
    {
        AdaptiveTemplate template = new AdaptiveTemplate {
            Name = (string)item["name"], Original = Convert.FromBase64String((string)item["original"]),
            Patched = Convert.FromBase64String((string)item["patched"]),
            OriginalLine = Convert.ToInt32(item["originalLineOffset"], CultureInfo.InvariantCulture),
            PatchedLine = Convert.ToInt32(item["patchedLineOffset"], CultureInfo.InvariantCulture),
            OriginalLineTableEnd = Convert.ToInt32(item["originalLineTableEnd"], CultureInfo.InvariantCulture),
            Edited = (bool)item["edited"]
        };
        if (template.Edited)
            template.PatchedPadding = Convert.ToInt32(item["patchedPadding"], CultureInfo.InvariantCulture);
        if (template.OriginalLine < 0 || template.OriginalLineTableEnd < template.OriginalLine + 9 ||
            template.OriginalLineTableEnd > template.Original.Length || template.PatchedLine < 0 ||
            template.PatchedLine > template.Patched.Length - 4)
            throw new InvalidDataException("适配契约记录异常：" + template.Name);
        return template;
    }

    private static bool AdaptiveProfilesMatch(AdaptiveModule[] modules)
    {
        if (modules[0].December17 != modules[1].December17) return false;
        if (modules.Any(x => x.Profile == AdaptiveIdleFrameFunctions))
            return AdaptiveIdleFrameInstalled(modules);
        return modules.All(x => x.State >= 0) &&
            (modules.Any(x => x.Profile >= AdaptiveLegacyFunctions) || modules[0].Profile == modules[1].Profile) &&
            (modules[0].Profile == AdaptiveCurrentFunctions || modules[0].Profile == AdaptiveBrokenCurrentFunctions) ==
            (modules[1].Profile == AdaptiveCurrentFunctions || modules[1].Profile == AdaptiveBrokenCurrentFunctions);
    }

    private static bool AdaptiveIdleFrameInstalled(AdaptiveModule[] modules)
    {
        return modules.All(x => x.State == 1 && x.Profile == AdaptiveIdleFrameFunctions);
    }

    private static bool AdaptiveCanInstallIdleFrame(Version version, AdaptiveModule[] modules)
    {
        return (modules.All(x => x.Profile == AdaptiveCurrentFunctions) ||
            (AdaptiveIdleFrameInstalled(modules) && !modules[1].SortedPanel)) &&
            ((IdleFrameGameVersion.Equals(version) && modules.All(x => !x.December17)) ||
             (new Version(0, 261215214, 7).Equals(version) && modules.All(x => x.December17)));
    }

    private static bool AdaptiveFunctionMatches(byte[] raw, int start, int size, byte[] reference, int line)
    {
        if (size != reference.Length) return false;
        for (int i = 0; i < size; i++)
            if ((i < line || i >= line + 4) && raw[start + i] != reference[i]) return false;
        return true;
    }

    // A stock lookup plus the reviewed stock table is sufficient to repair
    // the saved selection, but never sufficient to authorize package writes.
    private static bool AdaptiveHasOriginalFrameLookup(AdaptiveModule manager)
    {
        if (manager.Raw == null) return false;
        if (manager.State == 0 && manager.Profile == AdaptiveCurrentFunctions) return true;
        byte[] raw = manager.Raw;
        int nameSize = checked((int)AdaptiveUInt(raw, 0));
        if (nameSize <= 0 || nameSize > 256 || 4 + nameSize > raw.Length ||
            Encoding.UTF8.GetString(raw, 4, nameSize) != "SettingManager") return false;
        AdaptiveTemplate target = AdaptiveTemplates("manager", 0).Single(x => x.Name == "SettingManager.get_default_frame");
        int pos = 4 + nameSize, matches = 0;
        while (pos < raw.Length)
        {
            int size = checked((int)AdaptiveUInt(raw, pos)), start = checked(pos + 4);
            if (size <= 0 || start > raw.Length - size) throw new InvalidDataException("模块函数记录边界异常。");
            if (AdaptiveFunctionMatches(raw, start, size, target.Original, target.OriginalLine)) matches++;
            pos = checked(start + size);
        }
        return pos == raw.Length && matches == 1;
    }

    private static byte[] AdaptiveEditModule(string module, byte[] raw, bool alreadyPatched, int profile, bool december17 = false, bool sortedPanel = false)
    {
        string expectedName = module == "manager" ? "SettingManager" : "ui.PanelSetting";
        int nameSize = checked((int)AdaptiveUInt(raw, 0));
        if (nameSize <= 0 || nameSize > 256 || 4 + nameSize > raw.Length ||
            Encoding.UTF8.GetString(raw, 4, nameSize) != expectedName)
            throw new InvalidDataException("模块名称不匹配：" + module);
        List<AdaptiveTemplate> templates = AdaptiveTemplates(module, profile, december17, sortedPanel);
        int[] counts = new int[templates.Count];
        byte[] result = (byte[])raw.Clone();
        int pos = 4 + nameSize;
        while (pos < raw.Length)
        {
            int size = checked((int)AdaptiveUInt(raw, pos));
            int start = checked(pos + 4);
            if (size <= 0 || start > raw.Length - size) throw new InvalidDataException("模块函数记录边界异常。");
            for (int i = 0; i < templates.Count; i++)
            {
                AdaptiveTemplate t = templates[i];
                byte[] pattern = alreadyPatched ? t.Patched : t.Original;
                int patternLine = alreadyPatched ? t.PatchedLine : t.OriginalLine;
                if (!AdaptiveFunctionMatches(raw, start, size, pattern, patternLine)) continue;
                counts[i]++;
                if (!alreadyPatched && t.Edited)
                {
                    byte[] line = new byte[4];
                    Buffer.BlockCopy(raw, start + t.OriginalLine, line, 0, 4);
                    Buffer.BlockCopy(t.Patched, 0, result, start, size);
                    Buffer.BlockCopy(line, 0, result, start + t.PatchedLine, 4);
                }
            }
            pos = checked(start + size);
        }
        if (pos != raw.Length) throw new InvalidDataException("模块记录长度异常。");
        for (int i = 0; i < counts.Length; i++)
            if (counts[i] != 1) throw new InvalidDataException("帧率相关函数缺失、重复或语义发生变化：" + templates[i].Name);
        return result;
    }

    private static AdaptiveModule[] AdaptiveModules(FileStream lc, bool basePackage = false)
    {
        Dictionary<string, AdaptiveRecord> index = AdaptiveIndex(lc, true, basePackage);
        string[] names = {"manager", "panel"};
        AdaptiveModule[] result = new AdaptiveModule[2];
        for (int i = 0; i < result.Length; i++)
        {
            AdaptiveRecord r = index[names[i]];
            if (r.Compression != 2 || r.Length < 4096 || r.Length > 8 * 1024 * 1024 ||
                r.RawLength < r.Length || r.RawLength > 16 * 1024 * 1024)
                throw new InvalidDataException("目标记录压缩方式或大小不受支持：" + names[i]);
            AdaptiveModule m = new AdaptiveModule {Name = names[i], Record = r, Slot = ReadAt(lc, r.Offset, r.Length), State = -1, Profile = -1};
            AdaptiveClassify(m, i);
            result[i] = m;
        }
        return result;
    }

    private static void AdaptiveClassify(AdaptiveModule m, int index)
    {
        m.Raw = null;
        m.State = -1;
        m.Profile = -1;
        m.December17 = m.SortedPanel = false;
        string slotHash = Hash(m.Slot);
        if (index == 0 && slotHash == "A95BC03189E73E96EDB4E8DD3739C9E4EDD5547273154811F7136B204E5FCAE9") {m.State = 2; m.Profile = 0; return;}
        if (index == 0 && slotHash == "99851F4D8D60B7D633CD316536708B62988CF612233FC95A8A49A500C56C14CD") {m.State = 2; m.Profile = 1; return;}
        if (slotHash == (index == 0 ? "FC953B5733F582011C358967DA2F841C0A5D7E38133E9B413BC11237FCBE8C1B" : "F4DE5E7747E70E1DB640933D5BA71EBB99C055FDB2E400B6D67CFA9B059F60E2")) {m.State = 3; m.Profile = 1; return;}
        try { m.Raw = LifeAfterPresetLauncher.FpsDecodeLz4Exact(m.Slot, m.Record.RawLength); }
        catch (InvalidDataException) { return; }

        string rawHash = Hash(m.Raw);
        for (int profile = 0; profile < AdaptiveRawHashes.GetLength(0) / 2; profile++)
        {
            for (int state = 0; state < 2; state++)
            {
                if (rawHash != AdaptiveRawHashes[profile * 2 + index, state]) continue;
                m.PatchedRaw = AdaptiveEditModule(m.Name, m.Raw, state == 1, profile);
                if (Hash(m.PatchedRaw) != AdaptiveRawHashes[profile * 2 + index, 1])
                    throw new InvalidDataException("生成结果与已审查语义不一致。");
                m.Profile = profile;
                m.State = state;
                return;
            }
        }
        AdaptiveClassifyFunctions(m);
    }

    private static string AdaptiveNormalizedHash(FileStream f, AdaptiveModule[] modules)
    {
        using (SHA256 h = SHA256.Create())
        {
            long pos = 0;
            foreach (AdaptiveModule m in modules.OrderBy(x => x.Record.Offset))
            {
                if (m.Record.Offset < pos || m.Record.Offset + m.Record.Length > f.Length)
                    throw new InvalidDataException("目标记录边界重叠。");
                HashRange(f, h, pos, m.Record.Offset - pos);
                byte[] zeros = new byte[m.Record.Length];
                h.TransformBlock(zeros, 0, zeros.Length, null, 0);
                pos = m.Record.Offset + m.Record.Length;
            }
            HashRange(f, h, pos, f.Length - pos);
            h.TransformFinalBlock(new byte[0], 0, 0);
            return BitConverter.ToString(h.Hash).Replace("-", "");
        }
    }

    private static bool AdaptiveHasNativeSlots(string root)
    {
        try
        {
            using (FileStream lc = new FileStream(Path.Combine(root, "Documents", FileNames[1]), FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
            {
                if (!File.Exists(Path.Combine(root, "Documents", FileNames[0])) &&
                    !File.Exists(Path.Combine(root, FileNames[0])) && File.Exists(Path.Combine(root, FileNames[1])))
                {
                    using (FileStream full = File.OpenRead(Path.Combine(root, FileNames[1])))
                        if (AdaptiveModules(full, true).Any(m => m.State == 1)) return true;
                }
                AdaptiveModule[] modules = AdaptiveModules(lc);
                // The legacy mode may recognize an older manager of its own,
                // but must not overwrite a package with an unknown panel.
                return modules.Any(x => x.State == 1 || x.State == 3) || modules[1].State != 0;
            }
        }
        catch (Exception) { return false; }
    }

    private static void AdaptiveWriteFile(string path, byte[] data)
    {
        using (FileStream f = new FileStream(path, FileMode.CreateNew, FileAccess.Write, FileShare.None))
        { f.Write(data, 0, data.Length); f.Flush(true); }
        if (FileHash(path) != Hash(data)) throw new IOException("事务记录写入校验失败。");
    }

    private static bool AdaptiveSameLayout(AdaptiveModule[] left, AdaptiveModule[] right, bool relocated)
    {
        bool moved = false;
        for (int i = 0; i < 2; i++)
        {
            if (left[i].Record.Offset != right[i].Record.Offset) moved = true;
            if (left[i].Name != right[i].Name || left[i].Record.Length != right[i].Record.Length ||
                left[i].Record.RawLength != right[i].Record.RawLength || left[i].Record.Checksum1 != right[i].Record.Checksum1 ||
                left[i].Record.Checksum2 != right[i].Record.Checksum2 || left[i].Record.Compression != right[i].Record.Compression)
                return false;
        }
        // A change elsewhere in a package with unchanged slots is not proof of a relocation.
        return moved == relocated;
    }

    private static bool AdaptiveMediaMatches(FileStream lc, FileStream backup, AdaptiveModule[] modules, string expected)
    {
        var slots = NativeMediaPatch.VerifiedTransitions(lc, backup);
        if (slots == null) return false;
        foreach (AdaptiveModule m in modules) slots.Add(m.Record.Offset, new byte[m.Record.Length]);
        using (SHA256 h = SHA256.Create())
        {
            long pos = 0;
            foreach (var item in slots.OrderBy(x => x.Key))
            {
                if (item.Key < pos || item.Key + item.Value.Length > lc.Length) return false;
                HashRange(lc, h, pos, item.Key - pos);
                h.TransformBlock(item.Value, 0, item.Value.Length, null, 0);
                pos = item.Key + item.Value.Length;
            }
            HashRange(lc, h, pos, lc.Length - pos);
            h.TransformFinalBlock(new byte[0], 0, 0);
            return BitConverter.ToString(h.Hash).Replace("-", "") == expected;
        }
    }

    private AdaptiveRecovery AdaptiveRecoveryFromJournal(string dir, FileStream lc, AdaptiveModule[] current, string normalized,
        string relocatedRoot = null, string expectedCreated = null, bool fixedDelta = false)
    {
        bool relocated = relocatedRoot != null;
        string path = Path.Combine(dir, "adaptive-journal.json");
        if (!File.Exists(path) || (File.GetAttributes(path) & FileAttributes.ReparsePoint) != 0) return null;
        Dictionary<string, object> j = Json.Deserialize<Dictionary<string, object>>(File.ReadAllText(path, Encoding.UTF8));
        if ((string)j["schema"] != "native-adaptive-v1") return null;
        long length = Convert.ToInt64(j["length"], CultureInfo.InvariantCulture);
        string state = (string)j["state"];
        string operation = (string)j["operation"];
        if (state != "prepared" && state != "installed") return null;
        if (relocated)
        {
            if (state != "installed" || (string)j["operation"] != "apply" ||
                !String.Equals(j["root"] as string, relocatedRoot, StringComparison.OrdinalIgnoreCase) ||
                (string)j["createdUtc"] != expectedCreated ||
                !current.All(m => m.State == 1 && m.Profile == AdaptiveCurrentFunctions)) return null;
        }
        else if (length != lc.Length) return null;
        bool mediaChanged = !relocated && (string)j["normalized"] != normalized;
        if (mediaChanged && (state != "installed" || (string)j["archiveTarget"] != (fixedDelta ? "documents-lc" : "base-lc") ||
            j.ContainsKey("deltaOriginal"))) return null;
        object deltaHash;
        if (j.TryGetValue("deltaOriginal", out deltaHash))
        {
            string delta = Path.Combine(dir, "original-delta.npk");
            if (relocated || !File.Exists(delta) || (File.GetAttributes(delta) & FileAttributes.ReparsePoint) != 0 ||
                FileHash(delta) != (deltaHash as string)) return null;
        }
        string fullBackup = Path.Combine(dir, "script.py314.lc.npk.before");
        if (!File.Exists(fullBackup) || (File.GetAttributes(fullBackup) & FileAttributes.ReparsePoint) != 0) return null;
        AdaptiveModule[] backupModules;
        using (FileStream backup = new FileStream(fullBackup, FileMode.Open, FileAccess.Read, FileShare.Read))
        {
            if (backup.Length != length || AdaptiveStreamHash(backup) != (string)j["beforeSha256"]) return null;
            backupModules = AdaptiveModules(backup);
            if (!AdaptiveSameLayout(current, backupModules, relocated) ||
                AdaptiveNormalizedHash(backup, backupModules) != (string)j["normalized"]) return null;
            if (mediaChanged && !AdaptiveMediaMatches(lc, backup, current, (string)j["normalized"])) return null;
        }
        System.Collections.IList hashes = (System.Collections.IList)j["originalSha256"];
        if (hashes.Count != 2) return null;
        byte[][] original = new byte[2][];
        AdaptiveModule[] stock = new AdaptiveModule[2];
        for (int i = 0; i < 2; i++)
        {
            string originalPath = Path.Combine(dir, "original-" + i + ".bin");
            if ((File.GetAttributes(originalPath) & FileAttributes.ReparsePoint) != 0 ||
                new FileInfo(originalPath).Length != current[i].Record.Length) return null;
            original[i] = File.ReadAllBytes(originalPath);
            if (original[i].Length != current[i].Record.Length || Hash(original[i]) != (string)hashes[i]) return null;
            if (operation == "apply" && !original[i].SequenceEqual(backupModules[i].Slot)) return null;
            stock[i] = new AdaptiveModule { Name = current[i].Name, Record = current[i].Record, Slot = original[i] };
            AdaptiveClassify(stock[i], i);
            if (stock[i].State != 0) return null;
            if (operation == "sort-idle" && (!AdaptiveIdleFrameInstalled(backupModules) || backupModules[1].SortedPanel ||
                !backupModules[i].Raw.SequenceEqual(AdaptiveEditModule(stock[i].Name, stock[i].Raw, false,
                    AdaptiveIdleFrameFunctions, stock[i].December17)))) return null;
            if (operation == "upgrade-idle" && (backupModules[i].State != 1 ||
                backupModules[i].Profile != AdaptiveCurrentFunctions || !backupModules[i].Raw.SequenceEqual(stock[i].PatchedRaw))) return null;
            if (relocated && stock[i].Profile != AdaptiveCurrentFunctions) return null;
            if (state == "installed")
            {
                if (current[i].State == 0 && original[i].SequenceEqual(current[i].Slot)) continue;
                if (current[i].State != 1) return null;
                byte[] expected = stock[i].PatchedRaw;
                if (current[i].Profile == AdaptiveBrokenCurrentFunctions)
                {
                    AdaptiveModule old = new AdaptiveModule { Name = stock[i].Name, Raw = stock[i].Raw, State = -1, Profile = -1 };
                    AdaptiveClassifyFunctions(old, AdaptiveBrokenCurrentFunctions);
                    if (old.State != 0 || old.PatchedRaw == null) return null;
                    expected = old.PatchedRaw;
                }
                if (current[i].Profile == AdaptiveIdleFrameFunctions)
                    expected = AdaptiveEditModule(stock[i].Name, stock[i].Raw, false, AdaptiveIdleFrameFunctions, stock[i].December17, current[i].SortedPanel);
                if (!current[i].Raw.SequenceEqual(expected)) return null;
                // Both complete installed slots must be reproducible from this one original pair.
                if (relocated && !current[i].Slot.SequenceEqual(
                    LifeAfterPresetLauncher.FpsCompressLz4Fixed(expected, current[i].Record.Length))) return null;
            }
        }
        if (!AdaptiveProfilesMatch(stock)) return null;
        return new AdaptiveRecovery {Directory = dir, State = state, Original = original,
            FollowsUpdates = j.ContainsKey("followFromGameVersion"), Relocated = relocated, MediaChanged = mediaChanged};
    }

    private AdaptiveRecovery AdaptiveFindRecovery(string root, FileStream lc, AdaptiveModule[] modules, bool allowRelocation = false, bool fullTarget = false, bool fixedDelta = false)
    {
        string directory = BackupDirectory(root);
        if (Directory.Exists(directory))
        {
            string normalized = AdaptiveNormalizedHash(lc, modules);
            List<AdaptiveJournalCandidate> candidates = new List<AdaptiveJournalCandidate>();
            bool canRelocate = allowRelocation && modules.All(m => m.State == 1 && m.Profile == AdaptiveCurrentFunctions);
            AdaptiveJournalCandidate latest = null;
            bool ambiguous = false;
            foreach (string dir in Directory.GetDirectories(directory))
            {
                try
                {
                    if ((File.GetAttributes(dir) & FileAttributes.ReparsePoint) != 0) { canRelocate = false; continue; }
                    string path = Path.Combine(dir, "adaptive-journal.json");
                    if (!File.Exists(path)) continue;
                    if ((File.GetAttributes(path) & FileAttributes.ReparsePoint) != 0 || new FileInfo(path).Length > 65536)
                    { canRelocate = false; continue; }
                    Dictionary<string, object> j = Json.Deserialize<Dictionary<string, object>>(File.ReadAllText(path, Encoding.UTF8));
                    if ((string)j["schema"] != "native-adaptive-v1") { canRelocate = false; continue; }
                    object target;
                    bool baseJournal = j.TryGetValue("archiveTarget", out target) && (target as string) == "base-lc";
                    if (baseJournal != fullTarget) continue;
                    if ((fullTarget || fixedDelta) && (!String.Equals(j["root"] as string, root, StringComparison.OrdinalIgnoreCase) ||
                        j.ContainsKey("deltaOriginal"))) continue;
                    var entry = new AdaptiveJournalCandidate {Directory = dir, Created = (string)j["createdUtc"],
                        State = (string)j["state"], Operation = (string)j["operation"]};
                    // A verified rollback leaves the original installation active. Keep
                    // it eligible if e.g. a locked settings file interrupted recovery.
                    if (entry.State == "rolled-back" && entry.Operation == "restore") continue;
                    if (canRelocate)
                    {
                        DateTime created;
                        if (!String.Equals(j["root"] as string, root, StringComparison.OrdinalIgnoreCase) ||
                            !DateTime.TryParseExact(entry.Created, "O", CultureInfo.InvariantCulture, DateTimeStyles.RoundtripKind, out created) ||
                            created.Kind != DateTimeKind.Utc) canRelocate = false;
                        else if (latest == null || String.CompareOrdinal(entry.Created, latest.Created) > 0)
                        { latest = entry; ambiguous = false; }
                        else if (entry.Created == latest.Created) ambiguous = true;
                    }
                    if ((fullTarget || fixedDelta || (string)j["normalized"] == normalized) && Convert.ToInt64(j["length"], CultureInfo.InvariantCulture) == lc.Length)
                        candidates.Add(entry);
                }
                catch (Exception) { canRelocate = false; }
            }
            foreach (AdaptiveJournalCandidate candidate in candidates.OrderByDescending(x => x.Created, StringComparer.Ordinal).Take(200))
            {
                // A later completed restoration retires older prepared writes.
                // A failed restore, however, leaves the prior install in place.
                if (candidate.State == "restored" || (candidate.State == "rolled-back" && candidate.Operation == "apply")) break;
                if (candidate.State == "rolled-back") continue;
                if (candidate.State != "prepared" && candidate.State != "installed") break;
                try
                {
                    AdaptiveRecovery point = AdaptiveRecoveryFromJournal(candidate.Directory, lc, modules, normalized, null, null, fixedDelta);
                    if (point != null) return point;
                }
                catch (Exception) { }
                // Do not fall back to an older transaction if the latest one
                // for these exact outside-slot bytes is damaged or stale.
                break;
            }
            // Only an explicit recovery may use a relocated pair. Never fall back past a
            // retired, interrupted, ambiguous or damaged transaction for this installation.
            if (canRelocate && candidates.Count == 0 && latest != null && !ambiguous &&
                latest.State == "installed" && latest.Operation == "apply")
            {
                try { return AdaptiveRecoveryFromJournal(latest.Directory, lc, modules, normalized, root, latest.Created); }
                catch (Exception) { return null; }
            }
        }
        // v2.7.0's reviewed fever slots predate adaptive journals.  Only its
        // exact index metadata and its embedded official slots are accepted.
        if (modules.All(m => m.Profile == 1 && (m.State == 0 || m.State == 1 || m.State == 3)) &&
            (!modules.Any(m => m.State == 3) || modules.All(m => m.State == 3)) &&
            modules[0].Record.Length == 108926 && modules[0].Record.RawLength == 321019 &&
            modules[0].Record.Checksum1 == 1234500733U && modules[0].Record.Checksum2 == 3541560087U &&
            modules[1].Record.Length == 162653 && modules[1].Record.RawLength == 502316 &&
            modules[1].Record.Checksum1 == 1680435086U && modules[1].Record.Checksum2 == 3439556961U)
        {
            byte[][] originals = {Resource("manager.original.bin"), Resource("panel.original.bin")};
            if (Hash(originals[0]) == slots[1].OldHash && Hash(originals[1]) == slots[0].OldHash)
                return new AdaptiveRecovery {Directory = "内置的已审查发烧平台原始槽", State = "reviewed", Original = originals};
        }
        return null;
    }

    private Dictionary<string, object> AdaptiveResult(string root, string state, string message, string backup, bool restoreAvailable)
    {
        Dictionary<string, object> result = Result(root, state, message, backup);
        result["adaptation"] = "function-contracts";
        result["restoreAvailable"] = restoreAvailable;
        return result;
    }

    private Dictionary<string, object> AdaptiveStatus(string root)
    {
        using (AdaptiveFiles files = AdaptiveOpen(root, false))
        {
            AdaptiveVerifyTable(files);
            AdaptiveModule[] modules = AdaptiveModules(files.Lc);
            if (modules[0].State == 2 && modules[1].State == 0 && modules[0].Profile == modules[1].Profile)
                return AdaptiveResult(root, "legacy", "检测到旧版 120 帧接管；请先在工具的开发者选项中恢复，再启用游戏内四档。", null, false);
            if (modules.All(x => x.State == 3 && x.Profile == 1))
            {
                AdaptiveRecovery oldPrototype = AdaptiveFindRecovery(root, files.Lc, modules, false, files.FullTarget, files.FixedDelta);
                Dictionary<string, object> result = AdaptiveResult(root, "prototype", "检测到旧版 240 帧实验版；请先恢复原始帧率，再重新适配。", null, oldPrototype != null);
                result["applyAvailable"] = false;
                return result;
            }
            bool known = AdaptiveProfilesMatch(modules);
            AdaptiveRecovery recovery = AdaptiveFindRecovery(root, files.Lc, modules, !files.FullTarget, files.FullTarget, files.FixedDelta);
            if (files.BasePackage != null && ((!files.FullTarget && !files.FixedDelta) || files.Shadowed) && modules.Any(m => m.State == 1))
            {
                var unsafeStatus = AdaptiveResult(root, "partial",
                    files.FullTarget ? "更新后帧率模块已被覆盖，请先恢复完整包中的官方帧率。" : "检测到可能导致黑屏的增量包修改。请先恢复官方帧率，再启动游戏。", null, recovery != null);
                unsafeStatus["applyAvailable"] = false;
                return unsafeStatus;
            }
            if (recovery != null && recovery.Relocated)
            {
                var result = AdaptiveResult(root, "partial",
                    "帧率模块位置已变化，两个模块均与备份匹配。请先恢复官方帧率，再启动游戏。", null, true);
                result["relocatedRecovery"] = true;
                result["applyAvailable"] = false;
                return result;
            }
            if (recovery != null && recovery.State == "prepared")
                return AdaptiveResult(root, "partial", "检测到上次操作中断；可使用同版本事务备份恢复。", null, true);
            if (modules.Any(x => x.State == 1 && x.Profile == AdaptiveBrokenCurrentFunctions))
                return AdaptiveResult(root, "partial", recovery == null ? "检测到旧版高帧补丁，未找到与当前包体匹配的恢复备份。" : "检测到可能导致启动黑屏的旧版高帧补丁；请先使用黑屏修复，再启用新版高帧。", null, recovery != null);
            if (files.BasePackage != null && known && modules.All(x => x.State == 0))
            {
                var stockStatus = AdaptiveResult(root, "official", files.FixedDelta ? "已确认增量包内的两个帧率模块。启用时会先备份，完整包保持只读。" : files.FullTarget ? "将备份根目录完整包并等长替换两个帧率模块，增量包保持只读。" : CombinedNotice, null, false);
                stockStatus["applyAvailable"] = files.FullTarget || files.FixedDelta;
                return stockStatus;
            }
            if (known && modules.All(x => x.State == 0))
                return AdaptiveResult(root, "official", "当前帧率函数与数据表通过兼容性检查；启用时按当前包体生成。", null, false);
            if (!known)
            {
                throw new InvalidDataException("帧率相关函数、数据结构或补丁状态未通过兼容性检查，未修改包体。");
            }
            if (modules.Any(x => x.Profile >= AdaptiveLegacyFunctions && x.State == 1) && recovery == null)
                return AdaptiveResult(root, "partial", "未找到与当前帧率模块匹配的备份，请使用官方客户端修复游戏文件。", null, false);
            if (modules.All(x => x.State == 1))
            {
                bool idleFrame = AdaptiveIdleFrameInstalled(modules);
                bool upgradeIdle = recovery != null && AdaptiveCanInstallIdleFrame(AdaptiveGameVersion(files.Version), modules);
                Dictionary<string, object> result = AdaptiveResult(root, "native",
                    idleFrame && upgradeIdle ? "点击“启用游戏内 5 FPS”可将 5 帧移至列表首位。" :
                    idleFrame ? "游戏内 5 / 180 / 240 / 300 / 360 FPS 已启用。" :
                    upgradeIdle ? "可升级现有帧率补丁，加入游戏内 5 FPS。" :
                    "游戏内四档已启用。" + (recovery == null ? "未找到同版本恢复依据。" : ""), null, recovery != null);
                result["idleFrameAvailable"] = idleFrame;
                result["idleFrameUpgradeAvailable"] = upgradeIdle;
                result["followAvailable"] = recovery != null && recovery.State == "installed" &&
                    !recovery.FollowsUpdates && AdaptiveGameVersion(files.Version) != null;
                result["followsUpdates"] = recovery != null && recovery.FollowsUpdates;
                return result;
            }
            return AdaptiveResult(root, "partial", recovery == null ? "检测到不完整的帧率修改，未找到同版本恢复依据。" : "检测到不完整的帧率修改，可从同版本备份恢复。", null, recovery != null);
        }
    }

    private static void AdaptiveEnsureUpdateFinished(string root, AdaptiveFiles files)
    {
        EnsureStopped();
        AdaptiveCheckNoNewerPart(root);
        if ((files.FullTarget || files.FixedDelta) && (File.Exists(Path.Combine(root, FileNames[1] + ".part")) || File.Exists(Path.Combine(root, "Documents", FileNames[1] + ".part"))))
            throw new IOException("完整包更新尚未完成。");
        string part = Path.Combine(root, "Documents", FileNames[1] + ".part");
        if (File.Exists(part) && File.GetLastWriteTimeUtc(part) > files.LcWriteTime)
            throw new IOException("检测到比操作前包体更新的未完成更新文件，请完成更新后重试。");
        if (!files.TableExists.SequenceEqual(files.TablePaths.Select(File.Exists)) ||
            (files.Version != null) != File.Exists(Path.Combine(root, "Documents", "update.ini")))
            throw new IOException("游戏包或版本记录在操作期间发生变化，请完成更新后重试。");
    }

    private static Version AdaptiveGameVersion(FileStream versionFile)
    {
        if (versionFile == null || versionFile.Length > 65536) return null;
        string ini = Encoding.UTF8.GetString(ReadAt(versionFile, 0, (int)versionFile.Length));
        var matches = System.Text.RegularExpressions.Regex.Matches(ini, @"(?im)^[ \t]*version[ \t]*=[ \t]*([0-9]+(?:\.[0-9]+){2,3})[ \t]*\r?$");
        Version version;
        return matches.Count == 1 && Version.TryParse(matches[0].Groups[1].Value, out version) ? version : null;
    }

    private bool AdaptiveShouldRefresh(string root, Version current, FileStream lc)
    {
        string directory = BackupDirectory(root);
        if (!Directory.Exists(directory)) return false;
        Dictionary<string, object> latest = null;
        string latestCreated = null;
        foreach (string candidate in Directory.GetDirectories(directory))
        {
            try
            {
                if ((File.GetAttributes(candidate) & FileAttributes.ReparsePoint) != 0) continue;
                string path = Path.Combine(candidate, "adaptive-journal.json");
                if (!File.Exists(path) || new FileInfo(path).Length > 65536) continue;
                var journal = Json.Deserialize<Dictionary<string, object>>(File.ReadAllText(path, Encoding.UTF8));
                string state = journal["state"] as string;
                string created = journal["createdUtc"] as string;
                if ((string)journal["schema"] != "native-adaptive-v1" || state == "rolled-back" ||
                    !String.Equals(journal["root"] as string, root, StringComparison.OrdinalIgnoreCase) ||
                    String.IsNullOrEmpty(created) || String.CompareOrdinal(created, latestCreated) <= 0) continue;
                latest = journal;
                latestCreated = created;
            }
            catch (Exception)
            {
                // A damaged log does not establish an update preference.
            }
        }
        Version previous;
        object saved, length, normalized;
        if (latest == null || (string)latest["state"] != "installed" ||
            !latest.TryGetValue("followFromGameVersion", out saved)) return false;
        if (current != null && Version.TryParse(saved as string, out previous) && current.CompareTo(previous) > 0)
            return true;
        if (!latest.TryGetValue("length", out length) || Convert.ToInt64(length, CultureInfo.InvariantCulture) != lc.Length ||
            !latest.TryGetValue("normalized", out normalized)) return true;
        try { return !String.Equals(AdaptiveNormalizedHash(lc, AdaptiveModules(lc)), normalized as string, StringComparison.Ordinal); }
        catch (InvalidDataException) { return true; }
    }

    internal Dictionary<string, object> RefreshOnLaunch(string input)
    {
        if (IsGameRunning()) return null;
        string root = Resolve(input);
        if (!Directory.Exists(BackupDirectory(root))) return null;
        using (AdaptiveFiles files = AdaptiveOpen(root, false, true))
        {
            AdaptiveEnsureUpdateFinished(root, files);
            if (!AdaptiveShouldRefresh(root, AdaptiveGameVersion(files.Version), files.Lc)) return null;
            return AdaptiveResult(root, "update-review", "检测到游戏更新；为避免启动黑屏，已暂停自动写入帧率补丁。请先确认游戏能够正常启动，再按需手动适配。", null, false);
        }
    }

    private static void AdaptiveCheckNoNewerPart(string root)
    {
        if (AdaptiveHasNewerPart(root))
            throw new IOException("检测到比当前包体更新的未完成更新文件；请先完成官方更新并退出更新器。");
    }

    private static bool AdaptiveHasNewerPart(string root)
    {
        string part = Path.Combine(root, "Documents", FileNames[1] + ".part");
        string lc = Path.Combine(root, "Documents", FileNames[1]);
        return File.Exists(part) && File.GetLastWriteTimeUtc(part) > File.GetLastWriteTimeUtc(lc);
    }

    private static string AdaptiveStreamHash(FileStream f)
    {
        f.Position = 0;
        using (SHA256 h = SHA256.Create()) return BitConverter.ToString(h.ComputeHash(f)).Replace("-", "");
    }

    private static string AdaptiveHashWithSlots(FileStream f, AdaptiveModule[] modules, byte[][] replacement)
    {
        using (SHA256 h = SHA256.Create())
        {
            long pos = 0;
            foreach (int i in Enumerable.Range(0, 2).OrderBy(i => modules[i].Record.Offset))
            {
                AdaptiveRecord r = modules[i].Record;
                if (r.Offset < pos || replacement[i].Length != r.Length) throw new InvalidDataException("替换槽位边界异常。");
                HashRange(f, h, pos, r.Offset - pos);
                h.TransformBlock(replacement[i], 0, replacement[i].Length, null, 0);
                pos = r.Offset + r.Length;
            }
            HashRange(f, h, pos, f.Length - pos);
            h.TransformFinalBlock(new byte[0], 0, 0);
            return BitConverter.ToString(h.Hash).Replace("-", "");
        }
    }

    private static Dictionary<string, object> AdaptiveMakeJournal(string root, FileStream lc, AdaptiveModule[] modules,
        string directory, byte[][] originals, string operation, bool fullTarget)
    {
        string normalized = AdaptiveNormalizedHash(lc, modules);
        string beforeHash = AdaptiveStreamHash(lc);
        Backup(lc, Path.Combine(directory, "script.py314.lc.npk.before"), beforeHash);
        for (int i = 0; i < 2; i++) AdaptiveWriteFile(Path.Combine(directory, "original-" + i + ".bin"), originals[i]);
        Dictionary<string, object> journal = new Dictionary<string, object> {
            {"schema", "native-adaptive-v1"}, {"archiveTarget", fullTarget ? "base-lc" : "documents-lc"}, {"operation", operation}, {"root", root},
            {"state", "prepared"}, {"length", lc.Length}, {"normalized", normalized},
            {"beforeSha256", beforeHash}, {"originalSha256", originals.Select(Hash).ToArray()},
            {"createdUtc", DateTime.UtcNow.ToString("O")}
        };
        SaveJournal(Path.Combine(directory, "adaptive-journal.json"), journal);
        return journal;
    }

    private static void AdaptiveCheckSpace(string directory, long bytes)
    {
        if (new DriveInfo(Path.GetPathRoot(directory)).AvailableFreeSpace < bytes + 64L * 1024 * 1024)
            throw new IOException("游戏目录所在磁盘空间不足，无法创建同版本完整备份。");
    }

    // The explicit repair button restores a verified installed or interrupted
    // patch as well as stale settings. Preserve both recovery points.
    internal Dictionary<string, object> RepairStartup(string input)
    {
        string root = Resolve(input);
        EnsureStopped();
        Dictionary<string, object> status;
        try { status = Status(root); }
        catch (InvalidDataException) { return RepairStartupConfig(root); }
        string state = Convert.ToString(status["state"], CultureInfo.InvariantCulture);
        if (state == "official") return RepairStartupConfig(root);
        if (state == "native" || state == "partial" || state == "prototype")
        {
            object available;
            if (status.TryGetValue("restoreAvailable", out available) && !Convert.ToBoolean(available, CultureInfo.InvariantCulture))
                throw new InvalidDataException("未找到与当前游戏包完全匹配的恢复备份；请使用官方客户端修复游戏文件，启动器没有修改包体或配置。");
            Dictionary<string, object> restored = Restore(root, true);
            restored["message"] = (string)restored["message"] + "恢复前的包体和已有还原点均已保留。";
            return restored;
        }
        throw new InvalidDataException("当前帧率状态无法安全自动恢复，请先恢复对应的旧版接管模式或使用官方客户端修复游戏文件。");
    }

    // Recover only the outdated saved selection. No archive is modified and
    // an unknown module is still rejected by the normal adaptation path.
    internal Dictionary<string, object> RepairStartupConfig(string input)
    {
        string root = Resolve(input);
        EnsureStopped();
        using (Mutex mutex = new Mutex(false, "Local\\Native240OptionV03-" + Hash(Encoding.UTF8.GetBytes(root.ToUpperInvariant())).Substring(0, 20)))
        {
            if (!mutex.WaitOne(0)) throw new IOException("另一个工具正在操作此包体。");
            try
            {
                using (AdaptiveFiles files = AdaptiveOpen(root, false, true))
                {
                    AdaptiveEnsureUpdateFinished(root, files);
                    AdaptiveVerifyTable(files);
                    AdaptiveModule[] modules = AdaptiveModules(files.Lc);
                    if (modules.Any(x => x.State > 0))
                        throw new InvalidDataException("检测到已安装或不完整的帧率补丁，请先使用对应恢复功能。");
                    AdaptiveRecovery recovery = AdaptiveFindRecovery(root, files.Lc, modules, false, files.FullTarget, files.FixedDelta);
                    if (recovery != null && recovery.State == "prepared")
                        throw new InvalidDataException("检测到上次包体操作中断，请先恢复对应事务备份。");
                    if (!AdaptiveHasOriginalFrameLookup(modules[0]))
                        throw new InvalidDataException("无法确认原始帧率读取逻辑，未修改画质配置。");
                    string dir = Path.Combine(BackupDirectory(root), DateTime.UtcNow.ToString("yyyyMMdd-HHmmss") + "-startup-repair-" + Guid.NewGuid().ToString("N").Substring(0, 8));
                    NativeFpsConfigEdit config = PrepareConfig(root, dir);
                    if (config == null) return Result(root, "startup-ok", "画质配置没有遗留新增帧率档位，无需修复。", null);
                    try
                    {
                        Dictionary<string, object> journal = new Dictionary<string, object> {
                            {"schema", "native-startup-repair-v1"}, {"root", root}, {"state", "prepared"},
                            {"configBackup", config.Backup}, {"beforeSha256", Hash(config.Before)},
                            {"afterSha256", Hash(config.After)}, {"createdUtc", DateTime.UtcNow.ToString("O")}
                        };
                        string journalPath = Path.Combine(dir, "startup-repair-journal.json");
                        SaveJournal(journalPath, journal);
                        AdaptiveEnsureUpdateFinished(root, files);
                        try
                        {
                            WriteAt(config.Stream, 0, config.After); config.Stream.SetLength(config.After.Length); config.Stream.Flush(true);
                            if (Hash(ReadAt(config.Stream, 0, config.After.Length)) != Hash(config.After))
                                throw new IOException("画质配置写入校验失败。");
                            journal["state"] = "repaired"; SaveJournal(journalPath, journal);
                            return Result(root, "startup-repaired", "已备份画质配置并将失效的新增帧率档位恢复为官方 120 帧。", dir);
                        }
                        catch
                        {
                            WriteAt(config.Stream, 0, config.Before); config.Stream.SetLength(config.Before.Length); config.Stream.Flush(true);
                            if (Hash(ReadAt(config.Stream, 0, config.Before.Length)) != Hash(config.Before))
                                throw new IOException("画质配置回滚校验失败，请使用备份：" + config.Backup);
                            journal["state"] = "rolled-back"; SaveJournal(journalPath, journal);
                            throw;
                        }
                    }
                    finally { config.Stream.Dispose(); }
                }
            }
            finally { mutex.ReleaseMutex(); }
        }
    }

    private Dictionary<string, object> AdaptiveApply(string root, bool followUpdates, bool updateOnly = false)
    {
        using (Mutex mutex = new Mutex(false, "Local\\Native240OptionV03-" + Hash(Encoding.UTF8.GetBytes(root.ToUpperInvariant())).Substring(0, 20)))
        {
            if (!mutex.WaitOne(0)) throw new IOException("另一个工具正在操作此包体。");
            try
            {
                using (AdaptiveFiles files = AdaptiveOpen(root, true))
                {
                    Version packageVersion = AdaptiveGameVersion(files.Version);
                    Version gameVersion = followUpdates ? packageVersion : null;
                    if (updateOnly && !AdaptiveShouldRefresh(root, gameVersion, files.Lc)) return null;
                    AdaptiveEnsureUpdateFinished(root, files);
                    AdaptiveVerifyTable(files);
                    AdaptiveModule[] modules = AdaptiveModules(files.Lc);
                    if (modules.Any(x => x.State == 2))
                        throw new InvalidDataException("检测到旧版接管模式；请先在开发者选项中恢复官方帧率。");
                    if (modules.Any(x => x.State == 3))
                        throw new InvalidDataException("检测到旧版实验档位；请先恢复原始帧率再重新适配。");
                    if (!AdaptiveProfilesMatch(modules))
                        throw new InvalidDataException("帧率相关函数、数据结构或补丁状态未通过兼容性检查，未修改包体。");
                    AdaptiveRecovery existing = AdaptiveFindRecovery(root, files.Lc, modules, false, files.FullTarget, files.FixedDelta);
                    if (existing != null && existing.State == "prepared")
                        throw new InvalidDataException("检测到上次包体操作中断，请先恢复对应事务备份。");
                    bool installIdle = AdaptiveCanInstallIdleFrame(packageVersion, modules) || (files.FixedDelta && modules.All(m => m.State == 0));
                    bool upgradeIdle = installIdle && modules.All(x => x.State == 1) && existing != null && existing.State == "installed";
                    if (modules.All(x => x.State == 1) && !upgradeIdle)
                    {
                        if (existing == null && modules.Any(x => x.Profile >= AdaptiveLegacyFunctions))
                            throw new InvalidDataException("当前帧率修改与本地安装事务不符。");
                        bool idleFrame = AdaptiveIdleFrameInstalled(modules);
                        string message = idleFrame ? "游戏内 5 FPS 与四个高帧档已经安装。" : "游戏内四档已经安装，无需重复写入。";
                        if (existing != null && existing.State == "installed" && !existing.FollowsUpdates && gameVersion != null)
                        {
                            string path = Path.Combine(existing.Directory, "adaptive-journal.json");
                            var journal = Json.Deserialize<Dictionary<string, object>>(File.ReadAllText(path, Encoding.UTF8));
                            journal["followFromGameVersion"] = gameVersion.ToString();
                            SaveJournal(path, journal);
                            message = "已开启游戏更新提醒；更新后不会自动写入帧率补丁。";
                        }
                        var retained = AdaptiveResult(root, "native", message, null, existing != null);
                        retained["idleFrameAvailable"] = idleFrame;
                        return retained;
                    }
                    if (!upgradeIdle && modules.Any(x => x.State != 0))
                        throw new InvalidDataException("包体处于部分修改状态，请先恢复。");
                    if (upgradeIdle && existing.FollowsUpdates) gameVersion = packageVersion;
                    byte[][] before = modules.Select(x => x.Slot).ToArray();
                    byte[][] originals = upgradeIdle ? existing.Original : before;
                    if (installIdle)
                    {
                        for (int i = 0; i < modules.Length; i++)
                        {
                            AdaptiveModule m = modules[i];
                            byte[] stock = upgradeIdle ? LifeAfterPresetLauncher.FpsDecodeLz4Exact(originals[i], m.Record.RawLength) : m.Raw;
                            m.PatchedRaw = AdaptiveEditModule(m.Name, stock, false, AdaptiveIdleFrameFunctions, m.December17, i == 1);
                        }
                    }
                    List<FileStream> configs = new List<FileStream>();
                    try
                    {
                        string configDir = Path.Combine(root, "Documents", "configs");
                        string[] configPaths = new[] {"pcconfig", "qualityconfig", "optconfig"}.Select(name => Path.Combine(configDir, name)).ToArray();
                        bool[] configExists = configPaths.Select(File.Exists).ToArray();
                        foreach (string path in configPaths)
                        {
                            if (File.Exists(path)) configs.Add(new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.None));
                        }
                        FileStream quality = configs.FirstOrDefault(f => String.Equals(f.Name, configPaths[1], StringComparison.OrdinalIgnoreCase));
                        if (quality != null)
                        {
                            if (quality.Length > 8 * 1024 * 1024) throw new InvalidDataException("qualityconfig 尺寸异常。");
                            string text; int bom, start, end;
                            ParseNativeQuality(ReadAt(quality, 0, (int)quality.Length), out text, out bom, out start, out end);
                        }
                        string[] configHashes = configs.Select(AdaptiveStreamHash).ToArray();
                        byte[][] generated = modules.Select(m => LifeAfterPresetLauncher.FpsCompressLz4Fixed(m.PatchedRaw, m.Record.Length)).ToArray();
                        for (int i = 0; i < 2; i++)
                            if (!LifeAfterPresetLauncher.FpsDecodeLz4Exact(generated[i], modules[i].Record.RawLength).SequenceEqual(modules[i].PatchedRaw))
                                throw new InvalidDataException("生成槽位的反解校验失败。");
                        string dir = Path.Combine(BackupDirectory(root), DateTime.UtcNow.ToString("yyyyMMdd-HHmmss") + "-adaptive-" + Guid.NewGuid().ToString("N").Substring(0, 8));
                        Directory.CreateDirectory(dir);
                        AdaptiveCheckSpace(dir, files.Lc.Length);
                        Dictionary<string, object> journal = AdaptiveMakeJournal(root, files.Lc, modules, dir, originals, upgradeIdle ? (AdaptiveIdleFrameInstalled(modules) ? "sort-idle" : "upgrade-idle") : "apply", files.FullTarget);
                        if (gameVersion != null)
                        {
                            journal["followFromGameVersion"] = gameVersion.ToString();
                            SaveJournal(Path.Combine(dir, "adaptive-journal.json"), journal);
                        }
                        string expectedAfter = AdaptiveHashWithSlots(files.Lc, modules, generated);
                        AdaptiveEnsureUpdateFinished(root, files);
                        try
                        {
                            for (int i = 0; i < 2; i++) WriteAt(files.Lc, modules[i].Record.Offset, generated[i]);
                            files.Lc.Flush(true);
                            AdaptiveEnsureUpdateFinished(root, files);
                            AdaptiveModule[] after = AdaptiveModules(files.Lc);
                            if (!after.All(x => x.State == 1) || !AdaptiveProfilesMatch(after) ||
                                installIdle != AdaptiveIdleFrameInstalled(after) || (installIdle && !after[1].SortedPanel) ||
                                AdaptiveNormalizedHash(files.Lc, after) != (string)journal["normalized"] ||
                                AdaptiveStreamHash(files.Lc) != expectedAfter ||
                                !configExists.SequenceEqual(configPaths.Select(File.Exists)) ||
                                !configHashes.SequenceEqual(configs.Select(AdaptiveStreamHash), StringComparer.Ordinal))
                                throw new IOException("写入后校验失败。");
                            for (int i = 0; i < 2; i++) if (Hash(after[i].Slot) != Hash(generated[i])) throw new IOException("写入槽位校验失败。");
                            journal["state"] = "installed"; SaveJournal(Path.Combine(dir, "adaptive-journal.json"), journal);
                            var result = AdaptiveResult(root, "native", installIdle && AdaptiveIdleFrameInstalled(modules) ? "已将 5 帧移至列表首位，保留原有帧率选择。" :
                                installIdle ? "已添加游戏内 5 FPS，原有帧率档位和画质配置已保留。" :
                                "自动适配完成；原有配置已保留。请在游戏内选择所需帧率。", dir, true);
                            result["idleFrameAvailable"] = installIdle;
                            CommitArchive(root, files);
                            result["message"] = (string)result["message"] + BackupRetention.AfterNativeCommit(root, dir);
                            return result;
                        }
                        catch
                        {
                            if (files.Source != null && files.StagePath == null) throw;
                            if (files.Source == null)
                            {
                                for (int i = 0; i < 2; i++) WriteAt(files.Lc, modules[i].Record.Offset, before[i]);
                                files.Lc.Flush(true);
                                if (AdaptiveStreamHash(files.Lc) != (string)journal["beforeSha256"])
                                    throw new IOException("自动回滚校验失败，请勿启动游戏；完整备份：" + dir);
                            }
                            journal["state"] = "rolled-back"; SaveJournal(Path.Combine(dir, "adaptive-journal.json"), journal);
                            throw;
                        }
                    }
                    finally { foreach (FileStream f in configs) f.Dispose(); }
                }
            }
            finally { mutex.ReleaseMutex(); }
        }
    }

    private Dictionary<string, object> AdaptiveRestore(string root, bool preserveBackups = false)
    {
        using (Mutex mutex = new Mutex(false, "Local\\Native240OptionV03-" + Hash(Encoding.UTF8.GetBytes(root.ToUpperInvariant())).Substring(0, 20)))
        {
            if (!mutex.WaitOne(0)) throw new IOException("另一个工具正在操作此包体。");
            try
            {
                using (AdaptiveFiles files = AdaptiveOpen(root, true, false, true))
                {
                    AdaptiveEnsureUpdateFinished(root, files);
                    AdaptiveVerifyTable(files);
                    AdaptiveModule[] modules = AdaptiveModules(files.Lc);
                    AdaptiveRecovery recovery = AdaptiveFindRecovery(root, files.Lc, modules, !files.FullTarget, files.FullTarget, files.FixedDelta);
                    if (recovery == null)
                        throw new InvalidDataException("未找到与当前帧率模块匹配的备份，请使用官方客户端修复游戏文件。");
                    string dir = Path.Combine(BackupDirectory(root), DateTime.UtcNow.ToString("yyyyMMdd-HHmmss") + "-adaptive-restore-" + Guid.NewGuid().ToString("N").Substring(0, 8));
                    Directory.CreateDirectory(dir);
                    AdaptiveCheckSpace(dir, files.Lc.Length);
                    byte[][] before = modules.Select(x => x.Slot).ToArray();
                    Dictionary<string, object> journal = AdaptiveMakeJournal(root, files.Lc, modules, dir, recovery.Original, "restore", files.FullTarget);
                    if (recovery.Relocated)
                    {
                        journal["relocatedFrom"] = Path.GetFileName(recovery.Directory);
                        SaveJournal(Path.Combine(dir, "adaptive-journal.json"), journal);
                    }
                    string expectedAfter = AdaptiveHashWithSlots(files.Lc, modules, recovery.Original);
                    NativeFpsConfigEdit config = null;
                    bool wroteConfig = false, wroteSlots = false;
                    try
                    {
                        config = PrepareConfig(root, dir);
                        if (config != null)
                        {
                            journal["configBackup"] = Path.GetFileName(config.Backup);
                            journal["configBeforeSha256"] = Hash(config.Before);
                            SaveJournal(Path.Combine(dir, "adaptive-journal.json"), journal);
                        }
                        AdaptiveEnsureUpdateFinished(root, files);
                        // Reset an added index before returning the modules to stock;
                        // a crash cannot leave stock code with a newly written index.
                        if (config != null)
                        {
                            wroteConfig = true;
                            WriteAt(config.Stream, 0, config.After); config.Stream.SetLength(config.After.Length); config.Stream.Flush(true);
                            if (Hash(ReadAt(config.Stream, 0, config.After.Length)) != Hash(config.After)) throw new IOException("帧率配置恢复校验失败。");
                        }
                        for (int i = 0; i < 2; i++) {wroteSlots = true; WriteAt(files.Lc, modules[i].Record.Offset, recovery.Original[i]);}
                        files.Lc.Flush(true);
                        AdaptiveEnsureUpdateFinished(root, files);
                        AdaptiveModule[] after = AdaptiveModules(files.Lc);
                        if (!after.All(x => x.State == 0) || !AdaptiveProfilesMatch(after) ||
                            AdaptiveStreamHash(files.Lc) != expectedAfter || AdaptiveNormalizedHash(files.Lc, after) != (string)journal["normalized"])
                            throw new IOException("恢复后整包校验失败。");
                        RestoreDelta(files, recovery);
                        CommitArchive(root, files);
                        journal["state"] = "restored"; SaveJournal(Path.Combine(dir, "adaptive-journal.json"), journal);
                        string message = recovery.Relocated ? "已在新位置恢复官方帧率模块，保留了游戏更新内容。" : "已恢复同版本原始帧率模块。";
                        var result = AdaptiveResult(root, "official", message + (config != null ? "新增帧率选择已回退到 120 帧。" : ""), dir, false);
                        if (!preserveBackups && !recovery.Relocated) result["message"] = (string)result["message"] + BackupRetention.AfterNativeCommit(root, dir);
                        return result;
                    }
                    catch
                    {
                        if (files.Source != null && files.StagePath == null) throw;
                        if (wroteSlots && files.Source == null)
                        {
                            for (int i = 0; i < 2; i++) WriteAt(files.Lc, modules[i].Record.Offset, before[i]);
                            files.Lc.Flush(true);
                        }
                        if (config != null && wroteConfig)
                        {
                            WriteAt(config.Stream, 0, config.Before); config.Stream.SetLength(config.Before.Length); config.Stream.Flush(true);
                            if (Hash(ReadAt(config.Stream, 0, config.Before.Length)) != Hash(config.Before))
                                throw new IOException("配置回滚校验失败，请勿启动游戏；备份：" + dir);
                        }
                        if (files.Source == null && AdaptiveStreamHash(files.Lc) != (string)journal["beforeSha256"])
                            throw new IOException("恢复失败且回滚校验失败，请勿启动游戏；备份：" + dir);
                        journal["state"] = "rolled-back"; SaveJournal(Path.Combine(dir, "adaptive-journal.json"), journal);
                        throw;
                    }
                    finally { if (config != null) config.Stream.Dispose(); }
                }
            }
            finally { mutex.ReleaseMutex(); }
        }
    }
}

