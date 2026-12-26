using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.IO;
using System.Security.Cryptography;
using System.Text;

// Port of 猫猫的百宝箱 2.9.2 script patches for avatar / home photo / camp card.
// Patches are applied in place: the compressed slot keeps its original length and offset,
// the index table and local_finfo are left untouched, so the FPS patch on the same package
// keeps working.
internal static class NativeMediaPatch
{
    private const string AvatarEdit = "ui.PanelPlayerAvatarEdit";
    private const string AvatarCombine = "ui.PanelPlayerAvatarEditCombine";
    private const string CaptureModule = "components.avatar.CaptureComp";
    private const string AvatarEditQual = "PlayerAvatarEdit.do_change_avatar";
    private const string AvatarCombineQual = "PlayerAvatarEditCombine.do_change_avatar";

    private const uint AvatarEditId = 675542393u, AvatarEditSub = 1425467490u;
    private const uint AvatarCombineId = 19138539u, AvatarCombineSub = 3670755345u;
    private const uint CaptureId = 4131607653u, CaptureSub = 3690621424u;

    private static readonly byte[] Sig40 = Hex("0000000000000000000056010000000000000700310b3f5500000000000000000000000000000000");
    private static readonly byte[] OldBlock = Hex("7a4200000000000000003f4400000000000000000000000000000000000027004c3a3f47000000000000000000000000000000000000560000000000000056020000000000000700");
    private static readonly byte[] NewBlock = Hex("310a3f470000000000000000000000000000000000005600000000000000760222002200220022002200220022002200220022002200220022002200220022002200220022002200");
    private static readonly byte[] OldTag = Hex("d3106f6e5f61667465725f63617074757265");
    private static readonly byte[] NumTag = Hex("d310636170747572655f6f7672312e6a7067");

    private static readonly ModuleSpec[] AvatarSpecs = new[]
    {
        new ModuleSpec { Module = AvatarCombine, Qual = AvatarCombineQual, Id = AvatarCombineId, Sub = AvatarCombineSub, Kind = "avatar" },
        new ModuleSpec { Module = AvatarEdit, Qual = AvatarEditQual, Id = AvatarEditId, Sub = AvatarEditSub, Kind = "avatar" }
    };

    private static readonly ModuleSpec[] CaptureSpecs = new[]
    {
        new ModuleSpec { Module = CaptureModule, Qual = null, Id = CaptureId, Sub = CaptureSub, Kind = "capture" }
    };

    private static readonly ModuleSpec[] AllSpecs = new[]
    {
        AvatarSpecs[0], AvatarSpecs[1], CaptureSpecs[0]
    };

    internal sealed class ModuleSpec
    {
        public string Module, Qual, Kind;
        public uint Id, Sub;
    }

    internal sealed class Entry
    {
        public string Module;
        public uint Id, Sub, OffsetRaw, LengthRaw, RawLengthRaw, FlagRaw;
        public long Offset;
        public int Length, RawLength, IndexPosition;
        public uint Flag;
    }

    internal sealed class PackageIndex
    {
        public string Path;
        public long FileLength, IndexOffset, Count;
        public byte[] Index;
        public Dictionary<string, Entry> Found = new Dictionary<string, Entry>();
    }

    internal sealed class Edit
    {
        public int Off;
        public byte[] Old, New;
    }

    internal sealed class BackedUpSlot
    {
        public string Module;
        public long Offset;
        public int Length;
        public string SlotSha256;
        public byte[] Slot;
    }

    internal static Dictionary<string, object> LinkState(string path)
    {
        Dictionary<string, object> result = new Dictionary<string, object>();
        bool exists = Directory.Exists(path) || File.Exists(path);
        bool isDirectory = false, reparse = false;
        if (exists)
        {
            try
            {
                FileAttributes attributes = File.GetAttributes(path);
                isDirectory = (attributes & FileAttributes.Directory) != 0;
                reparse = (attributes & FileAttributes.ReparsePoint) != 0;
            }
            catch { }
        }
        result["ok"] = true;
        result["exists"] = exists;
        result["isDirectory"] = isDirectory;
        result["isReparsePoint"] = reparse;
        return result;
    }

    internal static Dictionary<string, object> Status(string root)
    {
        CheckRoot(root);
        PackageIndex[] packages = LoadPackages(root);
        Dictionary<string, object> result = new Dictionary<string, object>();
        result["ok"] = true;
        result["gameRunning"] = IsGameRunning();
        result["root"] = root;
        result["avatar"] = GroupStatus(packages, AvatarSpecs);
        result["capture"] = GroupStatus(packages, CaptureSpecs);
        return result;
    }

    internal static Dictionary<string, object> Apply(string root, string kind, string backupDir)
    {
        CheckRoot(root);
        string group = NormalizeKind(kind);
        ModuleSpec[] specs = group == "avatar" ? AvatarSpecs : CaptureSpecs;
        if (IsGameRunning())
            throw new InvalidOperationException("检测到游戏正在运行，请先完全退出游戏后再写入脚本补丁。");
        PackageIndex[] packages = LoadPackages(root);
        if (LegacyTarget(packages, specs) != null)
            throw new InvalidOperationException("请先还原旧版写入完整包的媒体补丁。");
        PackageIndex pkg = FindPackage(packages, specs);
        if (pkg == null)
            throw new InvalidOperationException("当前游戏脚本版本不受支持：找不到所需的媒体模块记录。");

        Dictionary<string, byte[]> raws = new Dictionary<string, byte[]>();
        Dictionary<string, byte[]> slots = new Dictionary<string, byte[]>();
        Dictionary<string, int> states = new Dictionary<string, int>();
        foreach (ModuleSpec spec in specs)
        {
            Entry e = pkg.Found[spec.Module];
            byte[] slot = ReadSlot(pkg.Path, e);
            byte[] raw = DecodeSlot(e, slot);
            if (ModuleTagOf(raw) != spec.Module)
                throw new InvalidDataException("模块内容与记录不匹配：" + spec.Module);
            int state = ClassifyModule(raw, spec);
            raws[spec.Module] = raw;
            slots[spec.Module] = slot;
            states[spec.Module] = state;
        }

        bool allPatched = true, allOriginal = true;
        foreach (int state in states.Values)
        {
            if (state != 1) allPatched = false;
            if (state != 0) allOriginal = false;
        }
        if (allPatched)
        {
            foreach (ModuleSpec spec in specs) states[spec.Module] = 1;
            return GroupResult("patched", pkg, specs, states, false, null);
        }
        if (!allOriginal)
            throw new InvalidOperationException("当前脚本处于部分补丁或版本不符状态，请先恢复原版脚本后再应用。");

        Dictionary<string, byte[]> newSlots = new Dictionary<string, byte[]>();
        foreach (ModuleSpec spec in specs)
        {
            Entry e = pkg.Found[spec.Module];
            byte[] raw = raws[spec.Module];
            byte[] patchedRaw = PatchModule(raw, spec);
            if (patchedRaw.Length != raw.Length)
                throw new InvalidDataException("补丁后模块长度变化：" + spec.Module);
            byte[] newSlot = LifeAfterPresetLauncher.FpsCompressLz4Fixed(patchedRaw, e.Length);
            if (newSlot.Length != e.Length)
                throw new InvalidDataException("压缩结果长度与原槽位不一致：" + spec.Module);
            if (!BytesEqual(LifeAfterPresetLauncher.FpsDecodeLz4Exact(newSlot, e.RawLength), patchedRaw))
                throw new InvalidDataException("压缩校验失败：" + spec.Module);
            newSlots[spec.Module] = newSlot;
        }

        string backupPath = BackupPath(root, group, pkg.Path, backupDir);
        CommitSlots(root, pkg, specs, slots, newSlots, 1,
            delegate { SaveBackup(backupPath, root, group, pkg, specs, slots); });
        foreach (ModuleSpec spec in specs) states[spec.Module] = 1;
        Dictionary<string, object> result = GroupResult("patched", pkg, specs, states, true, backupPath);
        result["ok"] = true;
        return result;
    }

    internal static Dictionary<string, object> Restore(string root, string kind, string backupDir)
    {
        CheckRoot(root);
        string group = NormalizeKind(kind);
        ModuleSpec[] specs = group == "avatar" ? AvatarSpecs : CaptureSpecs;
        if (IsGameRunning())
            throw new InvalidOperationException("检测到游戏正在运行，请先完全退出游戏后再还原脚本补丁。");
        PackageIndex[] packages = LoadPackages(root);
        PackageIndex pkg = LegacyTarget(packages, specs) ?? FindPackage(packages, specs);
        if (pkg == null)
        {
            Dictionary<string, object> missing = new Dictionary<string, object>();
            missing["ok"] = true;
            missing["kind"] = group;
            missing["state"] = "missing";
            missing["changed"] = false;
            return missing;
        }

        string backupPath = BackupPath(root, group, pkg.Path, backupDir);
        Dictionary<string, BackedUpSlot> backup = LoadBackup(backupPath, pkg, specs, root, group);

        Dictionary<string, int> states = new Dictionary<string, int>();
        Dictionary<string, byte[]> raws = new Dictionary<string, byte[]>();
        Dictionary<string, byte[]> currentSlots = new Dictionary<string, byte[]>();
        foreach (ModuleSpec spec in specs)
        {
            Entry e = pkg.Found[spec.Module];
            byte[] slot = ReadSlot(pkg.Path, e);
            currentSlots[spec.Module] = slot;
            byte[] raw = null;
            try { raw = DecodeSlot(e, slot); } catch { raw = null; }
            int state = -1;
            if (raw != null && ModuleTagOf(raw) == spec.Module)
            {
                raws[spec.Module] = raw;
                state = ClassifyModule(raw, spec);
            }
            states[spec.Module] = state;
        }

        bool allOriginal = true;
        foreach (int state in states.Values) if (state != 0) allOriginal = false;
        if (allOriginal)
        {
            Dictionary<string, object> done = GroupResult("original", pkg, specs, states, false, backupPath);
            done["ok"] = true;
            return done;
        }

        Dictionary<string, byte[]> replacements = new Dictionary<string, byte[]>();
        if (backup == null || backup.Count != specs.Length)
            throw new InvalidOperationException("缺少与当前游戏版本匹配的脚本备份，未修改游戏包。");
        foreach (ModuleSpec spec in specs)
        {
            Entry e = pkg.Found[spec.Module];
            BackedUpSlot saved;
            if (!backup.TryGetValue(spec.Module, out saved) || saved.Offset != e.Offset ||
                saved.Length != e.Length || saved.Slot.Length != e.Length ||
                !String.Equals(Sha256Hex(saved.Slot), saved.SlotSha256, StringComparison.OrdinalIgnoreCase))
                throw new InvalidDataException("脚本备份与当前模块不匹配。");
            byte[] plain = DecodeSlot(e, saved.Slot);
            if (ModuleTagOf(plain) != spec.Module || ClassifyModule(plain, spec) != 0)
                throw new InvalidDataException("原始脚本备份不可用。");
            byte[] live = currentSlots[spec.Module];
            if (BytesEqual(live, saved.Slot)) continue;
            if (states[spec.Module] != 1 || !BytesEqual(live,
                LifeAfterPresetLauncher.FpsCompressLz4Fixed(PatchModule(plain, spec), e.Length)))
                throw new InvalidDataException("脚本已更新或被其他程序修改，已保留现场和备份。");
            replacements.Add(spec.Module, saved.Slot);
        }
        CommitSlots(root, pkg, specs, currentSlots, replacements, 0, null);
        foreach (ModuleSpec spec in specs) states[spec.Module] = 0;
        Dictionary<string, object> result = GroupResult("original", pkg, specs, states, true, backupPath);
        result["ok"] = true;
        return result;
    }

    private static void CheckRoot(string root)
    {
        if (String.IsNullOrWhiteSpace(root) || !Directory.Exists(root))
            throw new InvalidOperationException("游戏目录不存在。");
    }

    private static string NormalizeKind(string kind)
    {
        string value = (kind ?? String.Empty).Trim().ToLowerInvariant();
        if (value == "avatar") return "avatar";
        if (value == "capture" || value == "photo" || value == "camp") return "capture";
        throw new ArgumentException("不支持的媒体类型：" + kind);
    }

    private static ModuleSpec[] SpecsFor(string module)
    {
        foreach (ModuleSpec spec in AllSpecs)
            if (spec.Module == module) return new[] { spec };
        return null;
    }

    // Only accept a complete group transition produced by this exact encoder.
    // Return the verified backup bytes for a read-only comparison, never for writing.
    internal static Dictionary<long, byte[]> VerifiedTransitions(FileStream current, FileStream backup)
    {
        PackageIndex pkg = LoadPackage(backup.Name);
        if (pkg == null) return null;
        var changes = new Dictionary<long, byte[]>();
        foreach (ModuleSpec[] group in new[] { AvatarSpecs, CaptureSpecs })
        {
            int direction = 0, changed = 0;
            foreach (ModuleSpec spec in group)
            {
                Entry e;
                if (!pkg.Found.TryGetValue(spec.Module, out e)) continue;
                byte[] a = ReadAt(backup, e.Offset, e.Length);
                byte[] b = ReadAt(current, e.Offset, e.Length);
                if (BytesEqual(a, b)) continue;
                byte[] raw = DecodeSlot(e, a);
                int state = ClassifyModule(raw, spec);
                if (state != 0 && state != 1) return null;
                int step = state == 0 ? 1 : -1;
                if (direction != 0 && direction != step) return null;
                direction = step;
                byte[] plain = state == 0 ? raw : DecodeSlot(e, b);
                if (ModuleTagOf(plain) != spec.Module || ClassifyModule(plain, spec) != 0 ||
                    !BytesEqual(LifeAfterPresetLauncher.FpsCompressLz4Fixed(PatchModule(plain, spec), e.Length),
                                state == 0 ? b : a)) return null;
                changes.Add(e.Offset, a);
                changed++;
            }
            if (changed != 0 && changed != group.Length) return null;
        }
        return changes.Count == 0 ? null : changes;
    }

    private static PackageIndex[] LoadPackages(string root)
    {
        List<PackageIndex> result = new List<PackageIndex>();
        foreach (string path in new[]
        {
            Path.Combine(root, "script.py314.lc.npk"),
            Path.Combine(root, "Documents", "script.py314.lc.npk")
        })
        {
            if (!File.Exists(path)) continue;
            if ((File.GetAttributes(path) & FileAttributes.ReparsePoint) != 0) throw new IOException("不支持链接游戏包。");
            PackageIndex pkg = LoadPackage(path);
            if (pkg != null) result.Add(pkg);
        }
        return result.ToArray();
    }

    private static PackageIndex LoadPackage(string path)
    {
        PackageIndex pkg = new PackageIndex { Path = path };
        using (FileStream fs = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
        {
            if (fs.Length < 1024 * 1024 || fs.Length > UInt32.MaxValue)
                throw new InvalidDataException("NPK 文件大小异常：" + path);
            byte[] header = LifeAfterPresetLauncher.FpsDecryptAesEcb(ReadAt(fs, 0, 32));
            if (Encoding.ASCII.GetString(header, 8, 4) != "NXPK" || U32(header, 12) != 3)
                throw new InvalidDataException("只支持已审查的 NXPK v3 格式：" + path);
            long indexOffset = U32(header, 16);
            long count = U32(header, 20);
            long size = checked(count * 48L);
            if (count < 1 || count > 500000 || indexOffset < 32 || size > Int32.MaxValue ||
                indexOffset + size > fs.Length)
                throw new InvalidDataException("NXPK 索引边界异常：" + path);
            pkg.FileLength = fs.Length;
            pkg.IndexOffset = indexOffset;
            pkg.Count = count;
            pkg.Index = LifeAfterPresetLauncher.FpsDecryptAesEcb(ReadAt(fs, indexOffset, (int)size));
        }

        Dictionary<ulong, ModuleSpec> lookup = new Dictionary<ulong, ModuleSpec>();
        foreach (ModuleSpec spec in AllSpecs)
            lookup[((ulong)spec.Id << 32) | spec.Sub] = spec;
        for (int pos = 0; pos < pkg.Index.Length; pos += 48)
        {
            uint id = U32(pkg.Index, pos), sub = U32(pkg.Index, pos + 4);
            ModuleSpec spec;
            if (!lookup.TryGetValue(((ulong)id << 32) | sub, out spec)) continue;
            uint offset = U32(pkg.Index, pos + 8);
            uint length = U32(pkg.Index, pos + 12);
            uint rawLength = U32(pkg.Index, pos + 16);
            uint flag = U32(pkg.Index, pos + 28);
            if (flag != 2 || length == 0 || length > 20000000 || rawLength > 20000000 ||
                offset < 32 || (ulong)offset + length > (ulong)pkg.IndexOffset)
                throw new InvalidDataException("媒体模块记录边界异常：" + spec.Module);
            if (pkg.Found.ContainsKey(spec.Module))
                throw new InvalidDataException("NXPK 中存在重复的模块记录：" + spec.Module);
            pkg.Found.Add(spec.Module, new Entry
            {
                Module = spec.Module, Id = id, Sub = sub,
                OffsetRaw = offset, LengthRaw = length, RawLengthRaw = rawLength, FlagRaw = flag,
                Offset = offset, Length = checked((int)length), RawLength = checked((int)rawLength), Flag = flag,
                IndexPosition = pos
            });
        }

        if (pkg.Found.Count < AllSpecs.Length)
            ScanPackageByTag(pkg);

        return pkg.Found.Count == 0 ? null : pkg;
    }

    private static void ScanPackageByTag(PackageIndex pkg)
    {
        using (FileStream fs = new FileStream(pkg.Path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
        {
            for (int pos = 0; pos < pkg.Index.Length; pos += 48)
            {
                uint flag = U32(pkg.Index, pos + 28);
                uint rawLength = U32(pkg.Index, pos + 16);
                uint length = U32(pkg.Index, pos + 12);
                uint offset = U32(pkg.Index, pos + 8);
                if (flag != 2 || rawLength < 500 || rawLength > 2000000 || length == 0 ||
                    length > 20000000 || offset < 32 || (ulong)offset + length > (ulong)pkg.IndexOffset)
                    continue;
                byte[] raw;
                try
                {
                    byte[] slot = ReadAt(fs, offset, (int)length);
                    byte[] buffer = new byte[rawLength];
                    int decoded = K4os.Compression.LZ4.LZ4Codec.Decode(slot, 0, slot.Length, buffer, 0, buffer.Length);
                    if (decoded != buffer.Length) continue;
                    raw = buffer;
                }
                catch { continue; }
                string tag = ModuleTagOf(raw);
                if (tag == null) continue;
                ModuleSpec spec = null;
                foreach (ModuleSpec candidate in AllSpecs)
                    if (candidate.Module == tag) { spec = candidate; break; }
                if (spec == null || pkg.Found.ContainsKey(spec.Module)) continue;
                pkg.Found.Add(spec.Module, new Entry
                {
                    Module = spec.Module, Id = U32(pkg.Index, pos), Sub = U32(pkg.Index, pos + 4),
                    OffsetRaw = offset, LengthRaw = length, RawLengthRaw = rawLength, FlagRaw = flag,
                    Offset = offset, Length = checked((int)length), RawLength = checked((int)rawLength), Flag = flag,
                    IndexPosition = pos
                });
            }
        }
    }

    private static PackageIndex FindPackage(PackageIndex[] packages, ModuleSpec[] specs)
    {
        // Documents overrides the base archive. Never patch a shadowed base module.
        for (int i = packages.Length - 1; i >= 0; --i)
        {
            PackageIndex pkg = packages[i];
            bool any = false, all = true;
            foreach (ModuleSpec spec in specs)
                if (pkg.Found.ContainsKey(spec.Module)) any = true; else all = false;
            if (any && !all) return null;
            if (all) return pkg;
        }
        return null;
    }

    // Older 4.0 test builds could have installed a patch in the shadowed base.
    // Offer its exact restoration before touching the effective overlay.
    private static PackageIndex LegacyTarget(PackageIndex[] packages, ModuleSpec[] specs)
    {
        if (packages.Length != 2 || FindPackage(packages, specs) != packages[1]) return null;
        PackageIndex lower = packages[0];
        foreach (ModuleSpec spec in specs) if (!lower.Found.ContainsKey(spec.Module)) return null;
        foreach (ModuleSpec spec in specs)
        {
            Entry entry = lower.Found[spec.Module];
            byte[] raw = DecodeSlot(entry, ReadSlot(lower.Path, entry));
            if (ModuleTagOf(raw) == spec.Module && ClassifyModule(raw, spec) == 1) return lower;
        }
        return null;
    }

    private static Dictionary<string, object> GroupStatus(PackageIndex[] packages, ModuleSpec[] specs)
    {
        PackageIndex legacy = LegacyTarget(packages, specs);
        PackageIndex pkg = legacy ?? FindPackage(packages, specs);
        if (pkg == null)
        {
            Dictionary<string, object> missing = new Dictionary<string, object>();
            missing["state"] = "missing";
            missing["package"] = "";
            missing["modules"] = new List<Dictionary<string, object>>();
            return missing;
        }
        Dictionary<string, int> states = new Dictionary<string, int>();
        foreach (ModuleSpec spec in specs)
        {
            Entry e = pkg.Found[spec.Module];
            int state;
            try
            {
                byte[] slot = ReadSlot(pkg.Path, e);
                byte[] raw = DecodeSlot(e, slot);
                state = ModuleTagOf(raw) == spec.Module ? ClassifyModule(raw, spec) : -1;
            }
            catch { state = -1; }
            states[spec.Module] = state;
        }
        return GroupResult(legacy == null ? CombineStates(states) : "shadowed", pkg, specs, states, false, null);
    }

    private static string CombineStates(Dictionary<string, int> states)
    {
        bool patched = true, original = true;
        foreach (int state in states.Values)
        {
            if (state != 1) patched = false;
            if (state != 0) original = false;
        }
        if (patched) return "patched";
        if (original) return "original";
        foreach (int state in states.Values)
            if (state == -1) return "unknown";
        return "partial";
    }

    private static Dictionary<string, object> GroupResult(
        string state, PackageIndex pkg, ModuleSpec[] specs, Dictionary<string, int> states,
        bool changed, string backupPath)
    {
        Dictionary<string, object> result = new Dictionary<string, object>();
        result["ok"] = true;
        result["state"] = state;
        result["package"] = pkg.Path;
        result["changed"] = changed;
        if (backupPath != null) result["backup"] = backupPath;
        List<Dictionary<string, object>> modules = new List<Dictionary<string, object>>();
        foreach (ModuleSpec spec in specs)
        {
            Entry e = pkg.Found[spec.Module];
            int moduleState;
            if (!states.TryGetValue(spec.Module, out moduleState))
                moduleState = ClassifyStoredState(state);
            Dictionary<string, object> m = new Dictionary<string, object>();
            m["name"] = spec.Module;
            m["state"] = StateName(moduleState);
            m["offset"] = e.Offset;
            m["length"] = e.Length;
            m["rawLength"] = e.RawLength;
            modules.Add(m);
        }
        result["modules"] = modules;
        return result;
    }

    private static int ClassifyStoredState(string state)
    {
        if (state == "patched") return 1;
        if (state == "original") return 0;
        return -1;
    }

    private static string StateName(int state)
    {
        if (state == 1) return "patched";
        if (state == 0) return "original";
        return "unknown";
    }

    private static int ClassifyModule(byte[] raw, ModuleSpec spec)
    {
        if (spec.Kind == "avatar") return ClassifyAvatar(raw, spec.Qual);
        return ClassifyCapture(raw);
    }

    private static byte[] PatchModule(byte[] raw, ModuleSpec spec)
    {
        if (spec.Kind == "avatar") return PatchAvatar(raw, spec.Qual);
        return PatchCapture(raw);
    }

    private static byte[] UnpatchModule(byte[] raw, ModuleSpec spec)
    {
        if (spec.Kind == "avatar") return UnpatchAvatar(raw, spec.Qual);
        return UnpatchCapture(raw);
    }

    private static int ClassifyAvatar(byte[] payload, string qual)
    {
        byte[] plain = Encoding.ASCII.GetBytes(qual);
        byte[] spaced = Encoding.ASCII.GetBytes(qual + "     ");
        if (IndexOf(payload, spaced, 0) >= 0) return 1;
        if (IndexOf(payload, plain, 0) >= 0) return 0;
        return -1;
    }

    private static byte[] PatchAvatar(byte[] payload, string qual)
    {
        byte[] uploadTag = TagStr("upload_data");
        int upOff = IndexOf(payload, uploadTag, 0);
        if (upOff < 0) throw new InvalidDataException("找不到 upload_data 锚点");

        byte[] takenTag = TagStr("taken_photo_data");
        int takenOff = -1;
        for (int start = 0; ;)
        {
            int i = IndexOf(payload, takenTag, start);
            if (i < 0 || i >= upOff) break;
            takenOff = i;
            start = i + 1;
        }
        if (takenOff < 0) throw new InvalidDataException("找不到 taken_photo_data 锚点");

        byte[] qualBytes = Encoding.ASCII.GetBytes(qual);
        int qualOff = -1;
        for (int start = 0; ;)
        {
            int i = IndexOf(payload, qualBytes, start);
            if (i < 0) break;
            int end = i + qualBytes.Length;
            if (end < payload.Length && payload[end] != (byte)'.' && i >= 2 &&
                payload[i - 2] == 0xD3 && payload[i - 1] == (byte)qualBytes.Length)
            {
                qualOff = i - 2;
                break;
            }
            start = i + 1;
        }
        if (qualOff < 0) throw new InvalidDataException("找不到 qualname 锚点");

        List<Edit> edits = new List<Edit>();
        edits.Add(new Edit { Off = takenOff, Old = takenTag, New = TagStr("taken_photo_path") });
        edits.Add(new Edit { Off = upOff, Old = uploadTag, New = TagStr("upload") });
        edits.Add(new Edit { Off = qualOff, Old = TagStr(qual), New = TagStr(qual + "     ") });
        edits.Sort(delegate(Edit a, Edit b) { return b.Off.CompareTo(a.Off); });
        byte[] result = ApplyEdits(payload, edits);
        if (result.Length != payload.Length) throw new InvalidDataException("头像补丁后模块长度变化");
        if (ClassifyAvatar(result, qual) != 1) throw new InvalidDataException("头像补丁校验失败");
        return result;
    }

    private static byte[] UnpatchAvatar(byte[] payload, string qual)
    {
        byte[] spaced = TagStr(qual + "     ");
        int qualOff = IndexOf(payload, spaced, 0);
        if (qualOff < 0) throw new InvalidDataException("找不到头像补丁标记");
        if (IndexOf(payload, spaced, qualOff + 1) >= 0) throw new InvalidDataException("头像补丁标记不唯一");

        int upOff = -1;
        byte[] uploadTag = TagStr("upload");
        for (int start = 0; ;)
        {
            int i = IndexOf(payload, uploadTag, start);
            if (i < 0 || i >= qualOff) break;
            upOff = i;
            start = i + 1;
        }
        if (upOff < 0) throw new InvalidDataException("找不到 upload 锚点");

        byte[] takenPatchedTag = TagStr("taken_photo_path");
        int takenOff = -1;
        for (int start = 0; ;)
        {
            int i = IndexOf(payload, takenPatchedTag, start);
            if (i < 0 || i >= upOff) break;
            takenOff = i;
            start = i + 1;
        }
        if (takenOff < 0) throw new InvalidDataException("找不到 taken_photo_path 锚点");

        List<Edit> edits = new List<Edit>();
        edits.Add(new Edit { Off = qualOff, Old = spaced, New = TagStr(qual) });
        edits.Add(new Edit { Off = upOff, Old = uploadTag, New = TagStr("upload_data") });
        edits.Add(new Edit { Off = takenOff, Old = takenPatchedTag, New = TagStr("taken_photo_data") });
        edits.Sort(delegate(Edit a, Edit b) { return b.Off.CompareTo(a.Off); });
        byte[] result = ApplyEdits(payload, edits);
        if (result.Length != payload.Length) throw new InvalidDataException("还原头像模块长度变化");
        if (ClassifyAvatar(result, qual) != 0) throw new InvalidDataException("头像还原校验失败");
        return result;
    }

    private static int FindCodeOff(byte[] payload)
    {
        int i = IndexOf(payload, Sig40, 0);
        return i < 0 ? -1 : i - 1500;
    }

    private static bool SliceEquals(byte[] payload, int offset, byte[] expected)
    {
        if (offset < 0 || offset + expected.Length > payload.Length) return false;
        for (int i = 0; i < expected.Length; i++)
            if (payload[offset + i] != expected[i]) return false;
        return true;
    }

    private static int ClassifyCapture(byte[] payload)
    {
        int code = FindCodeOff(payload);
        if (code < 0) return -1;
        if (code + 1202 > payload.Length || code + 1847 + OldTag.Length > payload.Length) return -1;
        if (SliceEquals(payload, code + 1130, NewBlock) && SliceEquals(payload, code + 1847, NumTag))
            return 1;
        if (!SliceEquals(payload, code + 998, new byte[] { 49, 3 })) return -1;
        if (!SliceEquals(payload, code + 1064, new byte[] { 49, 3 })) return -1;
        if (!SliceEquals(payload, code + 1098, new byte[] { 49, 3 })) return -1;
        if (!SliceEquals(payload, code + 1130, new byte[] { 122, 66 })) return -1;
        if (!SliceEquals(payload, code + 1200, new byte[] { 7, 0 })) return -1;
        if (!SliceEquals(payload, code + 1847, OldTag)) return -1;
        return 0;
    }

    private static byte[] PatchCapture(byte[] payload)
    {
        if (ClassifyCapture(payload) != 0)
            throw new InvalidDataException("payload 不是可打补丁的状态");
        int code = FindCodeOff(payload);
        if (code < 0) throw new InvalidDataException("找不到 CaptureComp.on_capture 的代码签名");
        byte[] result = (byte[])payload.Clone();
        result[code + 998] = 68;
        result[code + 999] = 5;
        result[code + 1064] = 68;
        result[code + 1065] = 5;
        result[code + 1098] = 68;
        result[code + 1099] = 5;
        Buffer.BlockCopy(NewBlock, 0, result, code + 1130, NewBlock.Length);
        if (!SliceEquals(result, code + 1847, OldTag))
            throw new InvalidDataException("找不到 on_after_capture 常量");
        Buffer.BlockCopy(NumTag, 0, result, code + 1847, NumTag.Length);
        if (ClassifyCapture(result) != 1) throw new InvalidDataException("拍照补丁校验失败");
        return result;
    }

    private static byte[] UnpatchCapture(byte[] payload)
    {
        if (ClassifyCapture(payload) != 1)
            throw new InvalidDataException("当前不是已打补丁状态，无法还原模块");
        int code = FindCodeOff(payload);
        if (code < 0) throw new InvalidDataException("找不到 CaptureComp.on_capture 的代码签名");
        byte[] result = (byte[])payload.Clone();
        result[code + 998] = 49;
        result[code + 999] = 3;
        result[code + 1064] = 49;
        result[code + 1065] = 3;
        result[code + 1098] = 49;
        result[code + 1099] = 3;
        Buffer.BlockCopy(OldBlock, 0, result, code + 1130, OldBlock.Length);
        Buffer.BlockCopy(OldTag, 0, result, code + 1847, OldTag.Length);
        if (ClassifyCapture(result) != 0) throw new InvalidDataException("拍照还原校验失败");
        return result;
    }

    private static byte[] ApplyEdits(byte[] source, List<Edit> edits)
    {
        List<byte> work = new List<byte>(source);
        foreach (Edit edit in edits)
        {
            if (edit.Off < 0 || edit.Off + edit.Old.Length > work.Count)
                throw new InvalidDataException("补丁偏移超出模块范围");
            for (int i = 0; i < edit.Old.Length; i++)
                if (work[edit.Off + i] != edit.Old[i])
                    throw new InvalidDataException("补丁锚点内容不匹配");
            work.RemoveRange(edit.Off, edit.Old.Length);
            work.InsertRange(edit.Off, edit.New);
        }
        return work.ToArray();
    }

    private static string ModuleTagOf(byte[] raw)
    {
        if (raw == null || raw.Length < 5) return null;
        int length = raw[0] | (raw[1] << 8) | (raw[2] << 16) | (raw[3] << 24);
        if (length <= 0 || length > 200 || 4 + length > raw.Length) return null;
        return Encoding.ASCII.GetString(raw, 4, length);
    }

    private static byte[] TagStr(string value)
    {
        byte[] ascii = Encoding.ASCII.GetBytes(value);
        if (ascii.Length > 255) throw new InvalidDataException("标签过长");
        byte[] tag = new byte[2 + ascii.Length];
        tag[0] = 0xD3;
        tag[1] = (byte)ascii.Length;
        Buffer.BlockCopy(ascii, 0, tag, 2, ascii.Length);
        return tag;
    }

    private static int IndexOf(byte[] data, byte[] pattern, int start)
    {
        if (start < 0) start = 0;
        int limit = data.Length - pattern.Length;
        for (int i = start; i <= limit; i++)
        {
            bool hit = true;
            for (int j = 0; j < pattern.Length; j++)
                if (data[i + j] != pattern[j]) { hit = false; break; }
            if (hit) return i;
        }
        return -1;
    }

    private static byte[] Hex(string value)
    {
        byte[] result = new byte[value.Length / 2];
        for (int i = 0; i < result.Length; i++)
            result[i] = Convert.ToByte(value.Substring(i * 2, 2), 16);
        return result;
    }

    private static uint U32(byte[] data, int offset)
    {
        return (uint)(data[offset] | (data[offset + 1] << 8) | (data[offset + 2] << 16) |
            (data[offset + 3] << 24));
    }

    private static byte[] ReadAt(FileStream stream, long offset, int length)
    {
        byte[] buffer = new byte[length];
        stream.Position = offset;
        int read = 0;
        while (read < length)
        {
            int n = stream.Read(buffer, read, length - read);
            if (n <= 0) throw new EndOfStreamException("NPK 读取不完整。");
            read += n;
        }
        return buffer;
    }

    private static byte[] ReadSlot(string path, Entry entry)
    {
        using (FileStream fs = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
            return ReadAt(fs, entry.Offset, entry.Length);
    }

    private static byte[] DecodeSlot(Entry entry, byte[] slot)
    {
        return LifeAfterPresetLauncher.FpsDecodeLz4Exact(slot, entry.RawLength);
    }

    private static bool BytesEqual(byte[] a, byte[] b)
    {
        if (ReferenceEquals(a, b)) return true;
        if (a == null || b == null || a.Length != b.Length) return false;
        for (int i = 0; i < a.Length; i++) if (a[i] != b[i]) return false;
        return true;
    }

    private static string Sha256Hex(byte[] data)
    {
        using (SHA256 sha = SHA256.Create())
        {
            byte[] hash = sha.ComputeHash(data);
            StringBuilder sb = new StringBuilder(hash.Length * 2);
            foreach (byte b in hash) sb.Append(b.ToString("x2"));
            return sb.ToString();
        }
    }

    private static string BackupPath(string root, string group, string packagePath, string backupDir)
    {
        string dir = String.IsNullOrWhiteSpace(backupDir)
            ? Path.Combine(root, "个性化备份", "脚本补丁")
            : backupDir;
        string key = Sha256Hex(Encoding.UTF8.GetBytes(Path.GetFullPath(packagePath).ToLowerInvariant()));
        return Path.Combine(dir, group + "-" + key.Substring(0, 16) + ".json");
    }

    private static void SaveBackup(string path, string root, string group, PackageIndex pkg,
        ModuleSpec[] specs, Dictionary<string, byte[]> slots)
    {
        string dir = Path.GetDirectoryName(path);
        if (!String.IsNullOrEmpty(dir)) Directory.CreateDirectory(dir);
        StringBuilder sb = new StringBuilder();
        sb.Append("{\"version\":2");
        sb.Append(",\"index\":").Append(JsonString(Sha256Hex(pkg.Index)));
        sb.Append(",\"build\":").Append(JsonString(BuildId(root)));
        sb.Append(",\"kind\":").Append(JsonString(group));
        sb.Append(",\"root\":").Append(JsonString(root));
        sb.Append(",\"package\":").Append(JsonString(pkg.Path));
        sb.Append(",\"fileLength\":").Append(pkg.FileLength);
        sb.Append(",\"time\":").Append(DateTime.UtcNow.Ticks);
        sb.Append(",\"modules\":[");
        bool first = true;
        foreach (ModuleSpec spec in specs)
        {
            Entry e = pkg.Found[spec.Module];
            byte[] slot = slots[spec.Module];
            if (!first) sb.Append(",");
            first = false;
            sb.Append("{\"module\":").Append(JsonString(spec.Module));
            sb.Append(",\"offset\":").Append(e.Offset);
            sb.Append(",\"length\":").Append(e.Length);
            sb.Append(",\"slotSha256\":").Append(JsonString(Sha256Hex(slot)));
            sb.Append(",\"originalSlot\":").Append(JsonString(Convert.ToBase64String(slot)));
            sb.Append("}");
        }
        sb.Append("]}");
        string temp = path + "." + Guid.NewGuid().ToString("N") + ".tmp";
        byte[] bytes = Encoding.UTF8.GetBytes(sb.ToString());
        using (var f = new FileStream(temp, FileMode.CreateNew, FileAccess.Write, FileShare.None))
        {
            f.Write(bytes, 0, bytes.Length);
            f.Flush(true);
        }
        if (File.Exists(path)) File.Replace(temp, path, temp + ".previous");
        else File.Move(temp, path);
        if (LoadBackup(path, pkg, specs, root, group) == null)
            throw new InvalidDataException("无法读回媒体补丁备份，未写入游戏包。");
    }

    private static string BuildId(string root)
    {
        string ini = Path.Combine(root, "Documents", "update.ini");
        if (!File.Exists(ini)) return "";
        var lines = new List<string>();
        foreach (string line in File.ReadAllLines(ini))
        {
            int eq = line.IndexOf('=');
            if (eq < 0) continue;
            string key = line.Substring(0, eq).Trim().ToLowerInvariant();
            if (key == "version" || key == "subversion") lines.Add(key + "=" + line.Substring(eq + 1).Trim());
        }
        return String.Join("|", lines.ToArray());
    }

    // Keep the original readable but deny writers while staging on its own volume.
    private static void CommitSlots(string root, PackageIndex pkg, ModuleSpec[] specs,
        Dictionary<string, byte[]> before, Dictionary<string, byte[]> next, int expected, Action persist)
    {
        string stage = pkg.Path + "." + Guid.NewGuid().ToString("N") + ".media-stage";
        string build = BuildId(root);
        using (var source = new FileStream(pkg.Path, FileMode.Open, FileAccess.Read, FileShare.Read | FileShare.Delete))
        {
            PackageIndex[] fresh = LoadPackages(root);
            PackageIndex current = LegacyTarget(fresh, specs) ?? FindPackage(fresh, specs);
            if (current == null || current.Path != pkg.Path || source.Length != pkg.FileLength ||
                !BytesEqual(current.Index, pkg.Index)) throw new IOException("游戏包布局已变化。");
            foreach (ModuleSpec spec in specs)
            {
                Entry e = pkg.Found[spec.Module];
                if (!BytesEqual(ReadAt(source, e.Offset, e.Length), before[spec.Module]))
                    throw new IOException("游戏脚本已发生变化，请重新读取。");
            }
            try
            {
                using (var target = new FileStream(stage, FileMode.CreateNew, FileAccess.ReadWrite, FileShare.None))
                {
                    source.Position = 0;
                    source.CopyTo(target);
                    foreach (var pair in next)
                    {
                        Entry e = pkg.Found[pair.Key];
                        if (pair.Value.Length != e.Length) throw new InvalidDataException("模块长度异常。");
                        target.Position = e.Offset;
                        target.Write(pair.Value, 0, e.Length);
                    }
                    target.Flush(true);
                    foreach (var pair in before)
                    {
                        Entry e = pkg.Found[pair.Key];
                        byte[] slot;
                        if (!next.TryGetValue(pair.Key, out slot)) slot = pair.Value;
                        if (!BytesEqual(ReadAt(target, e.Offset, e.Length), slot))
                            throw new IOException("补丁副本写入校验失败。");
                    }
                }
                VerifyPackage(stage, specs, expected);
                if (persist != null) persist();
                if (IsGameRunning() || BuildId(root) != build ||
                    File.Exists(Path.Combine(root, "script.py314.lc.npk.part")) ||
                    File.Exists(Path.Combine(root, "Documents", "script.py314.lc.npk.part")))
                    throw new IOException("游戏正在运行或更新，已停止写入。");
                File.Replace(stage, pkg.Path, null);
            }
            finally { TryDelete(stage); }
        }
    }

    private static Dictionary<string, BackedUpSlot> LoadBackup(string path, PackageIndex pkg, ModuleSpec[] specs, string game, string group)
    {
        if (!File.Exists(path)) return null;
        try
        {
            string text = File.ReadAllText(path, Encoding.UTF8);
            {
                System.Web.Script.Serialization.JavaScriptSerializer js =
                    new System.Web.Script.Serialization.JavaScriptSerializer();
                Dictionary<string, object> root = js.Deserialize<Dictionary<string, object>>(text);
                if (root == null || (string)root["root"] != game || (string)root["kind"] != group) return null;
                int schema = Convert.ToInt32(root["version"]);
                // Legacy backups are accepted only after exact forward reproduction of every slot.
                if (schema != 1 && schema != 2) return null;
                if (schema == 2 && ((string)root["index"] != Sha256Hex(pkg.Index) ||
                    (string)root["build"] != BuildId(game))) return null;
                if (Convert.ToInt64(root["fileLength"]) != pkg.FileLength) return null;
                if ((string)root["package"] != pkg.Path) return null;
                Dictionary<string, BackedUpSlot> result = new Dictionary<string, BackedUpSlot>();
                foreach (object item in (System.Collections.IList)root["modules"])
                {
                    Dictionary<string, object> m = (Dictionary<string, object>)item;
                    BackedUpSlot saved = new BackedUpSlot();
                    saved.Module = (string)m["module"];
                    saved.Offset = Convert.ToInt64(m["offset"]);
                    saved.Length = Convert.ToInt32(m["length"]);
                    saved.SlotSha256 = (string)m["slotSha256"];
                    saved.Slot = Convert.FromBase64String((string)m["originalSlot"]);
                    result[saved.Module] = saved;
                }
                return result;
            }
        }
        catch { return null; }
    }

    private static string JsonString(string value)
    {
        if (value == null) return "null";
        StringBuilder sb = new StringBuilder("\"");
        foreach (char c in value)
        {
            switch (c)
            {
                case '"': sb.Append("\\\""); break;
                case '\\': sb.Append("\\\\"); break;
                case '\n': sb.Append("\\n"); break;
                case '\r': sb.Append("\\r"); break;
                case '\t': sb.Append("\\t"); break;
                default:
                    if (c < 32) sb.Append("\\u").Append(((int)c).ToString("x4"));
                    else sb.Append(c);
                    break;
            }
        }
        return sb.Append("\"").ToString();
    }

    private static void TryDelete(string path)
    {
        try { if (File.Exists(path)) File.Delete(path); } catch { }
    }

    private static void VerifyPackage(string path, ModuleSpec[] specs, int expectedState)
    {
        PackageIndex pkg = LoadPackage(path);
        foreach (ModuleSpec spec in specs)
        {
            Entry e;
            if (!pkg.Found.TryGetValue(spec.Module, out e))
                throw new InvalidDataException("写入后找不到模块：" + spec.Module);
            byte[] raw = DecodeSlot(e, ReadSlot(path, e));
            int state = ModuleTagOf(raw) == spec.Module ? ClassifyModule(raw, spec) : -1;
            if (state != expectedState)
                throw new InvalidDataException("写入后模块状态校验失败：" + spec.Module);
        }
    }

    private static readonly string[] MediaProcesses = { "mrzh_launcher", "lifeafter", "mingrizhihou" };

    [DllImport("kernel32.dll")]
    private static extern IntPtr OpenProcess(uint access, bool inherit, int pid);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode)]
    private static extern bool QueryFullProcessImageName(IntPtr process, int flags, StringBuilder path, ref int length);
    [DllImport("kernel32.dll")]
    private static extern bool TerminateProcess(IntPtr process, uint code);
    [DllImport("kernel32.dll")]
    private static extern bool CloseHandle(IntPtr handle);

    internal static void CloseMediaClients(string root)
    {
        CheckRoot(root);
        int session;
        using (Process own = Process.GetCurrentProcess()) session = own.SessionId;
        for (int pass = 0; pass < 3; pass++)
        {
            foreach (string name in MediaProcesses)
            foreach (Process proc in Process.GetProcessesByName(name))
            using (proc)
            {
                IntPtr handle = IntPtr.Zero;
                try
                {
                    if (proc.SessionId != session) continue;
                    // PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION. Verify and terminate on the same handle.
                    handle = OpenProcess(0x1001, false, proc.Id);
                    if (handle == IntPtr.Zero) continue;
                    var image = new StringBuilder(32768);
                    int length = image.Capacity;
                    if (QueryFullProcessImageName(handle, 0, image, ref length) &&
                        String.Equals(Path.GetFileName(image.ToString()), name + ".exe", StringComparison.OrdinalIgnoreCase))
                        TerminateProcess(handle, 1);
                }
                catch (InvalidOperationException) { }
                catch (System.ComponentModel.Win32Exception) { }
                finally { if (handle != IntPtr.Zero) CloseHandle(handle); }
            }
            System.Threading.Thread.Sleep(400);
            if (!IsGameRunning()) return;
        }
    }

    internal static bool IsGameRunning()
    {
        // Fail closed when process enumeration fails. Never treat an error as an idle client.
        foreach (string name in MediaProcesses)
        {
            Process[] processes = Process.GetProcessesByName(name);
            foreach (Process process in processes) process.Dispose();
            if (processes.Length != 0) return true;
        }
        return false;
    }
}
