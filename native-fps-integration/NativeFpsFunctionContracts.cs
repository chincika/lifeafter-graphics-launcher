using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text;

internal sealed partial class NativeFpsTool
{
    private sealed class AdaptiveFunctionRecord
    {
        internal int Start, Length;
        internal string Name;
    }

    // Read the framed NeoX marshal objects to resolve qualified names and detect
    // duplicate definitions, including duplicates with a different body.
    private sealed class AdaptiveMarshalFrame
    {
        private readonly byte[] raw;
        private readonly int end;
        private readonly List<string> references = new List<string>();
        private int position;

        internal AdaptiveMarshalFrame(byte[] bytes, int start, int length)
        {
            raw = bytes;
            position = start;
            end = start + length;
        }

        private int Take(int count)
        {
            if (count < 0 || count > end - position)
                throw new InvalidDataException("函数记录字段越界。");
            int start = position;
            position += count;
            return start;
        }

        private int ReadInt() { return BitConverter.ToInt32(raw, Take(4)); }

        private string ReadObject(int depth)
        {
            if (depth > 64 || references.Count > 65536)
                throw new InvalidDataException("函数记录嵌套或引用过多。");
            byte tag = raw[Take(1)];
            int reference = -1;
            if ((tag & 0x80) != 0)
            {
                reference = references.Count;
                references.Add(null);
            }
            string value = null;
            int kind = tag & 0x7f;
            switch (kind)
            {
                case 0x73:
                    Take(20);
                    for (int i = 0; i < 8; i++) value = ReadObject(depth + 1);
                    Take(4);
                    ReadObject(depth + 1);
                    ReadObject(depth + 1);
                    return value;
                case 0x2e:
                case 0x75:
                case 0x72:
                case 0x41:
                    int count = kind == 0x2e ? raw[Take(1)] : kind == 0x41 ? 3 : ReadInt();
                    if (count < 0 || count > end - position)
                        throw new InvalidDataException("函数记录容器长度异常。");
                    for (int i = 0; i < count; i++) ReadObject(depth + 1);
                    break;
                case 0x53:
                case 0x79:
                    int shortLength = raw[Take(1)];
                    value = Encoding.ASCII.GetString(raw, Take(shortLength), shortLength);
                    break;
                case 0x28:
                    int length = ReadInt();
                    value = Encoding.UTF8.GetString(raw, Take(length), length);
                    break;
                case 0x7b:
                    Take(ReadInt());
                    break;
                case 0x3e:
                    Take(4);
                    break;
                case 0x30:
                    Take(8);
                    break;
                case 0x3f:
                    long digits = Math.Abs((long)ReadInt());
                    if (digits > (end - position) / 2) throw new InvalidDataException("函数记录数字越界。");
                    Take((int)digits * 2);
                    break;
                case 0x5a:
                    int index = ReadInt();
                    if (index < 0 || index >= references.Count) throw new InvalidDataException("函数记录引用越界。");
                    value = references[index];
                    break;
                case 0x78:
                case 0x3c:
                case 0x7a:
                    break;
                default:
                    throw new InvalidDataException("未知函数记录对象类型。");
            }
            if (reference >= 0) references[reference] = value;
            return value;
        }

        internal string ReadName()
        {
            if (position == end || (raw[position] & 0x7f) != 0x73)
                throw new InvalidDataException("模块包含非函数记录。");
            string name = ReadObject(0);
            if (String.IsNullOrEmpty(name) || position != end)
                throw new InvalidDataException("函数记录名称或长度异常。");
            return name;
        }
    }

    private static List<AdaptiveFunctionRecord> AdaptiveReadFunctions(AdaptiveModule module)
    {
        byte[] raw = module.Raw;
        string expected = module.Name == "manager" ? "SettingManager" : "ui.PanelSetting";
        uint nameLength = AdaptiveUInt(raw, 0);
        if (nameLength != expected.Length || raw.Length - 4 < nameLength ||
            Encoding.ASCII.GetString(raw, 4, (int)nameLength) != expected)
            throw new InvalidDataException("目标模块名称异常：" + module.Name);
        List<AdaptiveFunctionRecord> records = new List<AdaptiveFunctionRecord>();
        for (int pos = 4 + (int)nameLength; pos < raw.Length;)
        {
            uint length = AdaptiveUInt(raw, pos);
            int start = pos + 4;
            if (length == 0 || length > raw.Length - start || records.Count >= 10000)
                throw new InvalidDataException("模块函数记录边界异常。");
            records.Add(new AdaptiveFunctionRecord { Start = start, Length = (int)length,
                Name = new AdaptiveMarshalFrame(raw, start, (int)length).ReadName() });
            pos = start + (int)length;
        }
        return records;
    }

    private static bool AdaptiveBytesMatch(byte[] raw, int start, byte[] reference, int offset, int count)
    {
        for (int i = 0; i < count; i++)
            if (raw[start + i] != reference[offset + i]) return false;
        return true;
    }

    private static bool AdaptiveStockFunctionMatches(byte[] raw, AdaptiveFunctionRecord record, AdaptiveTemplate template)
    {
        int header = template.OriginalLine + 4;
        if (record.Length < header + 5 || raw[record.Start + header] != template.Original[header] ||
            (template.Original[header] & 0x7f) != 0x7b ||
            !AdaptiveBytesMatch(raw, record.Start, template.Original, 0, template.OriginalLine))
            return false;
        uint lineTableBytes = AdaptiveUInt(raw, record.Start + header + 1);
        int tail = template.Original.Length - template.OriginalLineTableEnd;
        if (lineTableBytes != record.Length - header - 5 - tail) return false;
        return AdaptiveBytesMatch(raw, record.Start + record.Length - tail, template.Original, template.OriginalLineTableEnd, tail);
    }

    private static bool AdaptivePatchedFunctionMatches(byte[] raw, AdaptiveFunctionRecord record, AdaptiveTemplate template)
    {
        if (!template.Edited) return AdaptiveStockFunctionMatches(raw, record, template);
        int pad = template.PatchedPadding + 1;
        int oldCount = checked((int)AdaptiveUInt(template.Patched, pad));
        int bytes = record.Length - (template.Patched.Length - oldCount);
        if (bytes < 0 || record.Length < pad + 4 ||
            AdaptiveUInt(raw, record.Start + pad) != bytes ||
            !AdaptiveBytesMatch(raw, record.Start, template.Patched, 0, pad))
            return false;
        int padding = record.Start + pad + 4;
        for (int i = 0; i < bytes; i++) if (raw[padding + i] != 0) return false;
        int tail = pad + 4 + oldCount;
        int prefixBytes = template.PatchedLine - tail;
        return AdaptiveBytesMatch(raw, padding + bytes, template.Patched, tail, prefixBytes) &&
            AdaptiveBytesMatch(raw, padding + bytes + prefixBytes + 4, template.Patched,
                template.PatchedLine + 4, template.Patched.Length - template.PatchedLine - 4);
    }

    private static byte[] AdaptiveBuildFunctions(byte[] raw, List<AdaptiveFunctionRecord> records,
        Dictionary<string, AdaptiveTemplate> matches, bool legacyLayout)
    {
        // Function boundaries are part of the runtime layout. Never borrow
        // padding from another function when creating a new patch. The old
        // layout is reconstructed only to verify a recovery transaction.
        int available = 0;
        var edited = records.Where(r => matches.ContainsKey(r.Name) && matches[r.Name].Edited).ToArray();
        if (legacyLayout)
        {
            foreach (AdaptiveFunctionRecord record in edited)
            {
                AdaptiveTemplate template = matches[record.Name];
                int padding = checked((int)AdaptiveUInt(template.Patched, template.PatchedPadding + 1));
                available = checked(available + record.Length - template.Patched.Length + padding);
            }
            if (available < 0) throw new InvalidDataException("旧版帧率函数容量异常。");
        }
        using (MemoryStream result = new MemoryStream(raw.Length))
        {
            result.Write(raw, 0, records[0].Start - 4);
            foreach (AdaptiveFunctionRecord record in records)
            {
                AdaptiveTemplate template;
                if (!matches.TryGetValue(record.Name, out template) || !template.Edited)
                {
                    result.Write(raw, record.Start - 4, record.Length + 4);
                    continue;
                }
                int pad = template.PatchedPadding + 1;
                int oldPadding = checked((int)AdaptiveUInt(template.Patched, pad));
                int minimum = template.Patched.Length - oldPadding;
                int padding = legacyLayout
                    ? (record == edited[edited.Length - 1] ? available : Math.Min(available, Math.Max(0, record.Length - minimum)))
                    : record.Length - minimum;
                if (padding < 0) throw new InvalidDataException("新版帧率函数容量不足，无法保持原始函数位置。");
                if (legacyLayout) available -= padding;
                byte[] output = new byte[minimum + padding];
                Buffer.BlockCopy(template.Patched, 0, output, 0, pad);
                Buffer.BlockCopy(BitConverter.GetBytes(padding), 0, output, pad, 4);
                int tail = pad + 4 + oldPadding;
                Buffer.BlockCopy(template.Patched, tail, output, pad + 4 + padding, template.Patched.Length - tail);
                Buffer.BlockCopy(raw, record.Start + template.OriginalLine, output,
                    template.PatchedLine - oldPadding + padding, 4);
                result.Write(BitConverter.GetBytes(output.Length), 0, 4);
                result.Write(output, 0, output.Length);
            }
            if (result.Length != raw.Length) throw new InvalidDataException("生成后的模块长度异常。");
            return result.ToArray();
        }
    }

    private static void AdaptiveClassifyFunctions(AdaptiveModule module, int onlyProfile = -1)
    {
        List<AdaptiveFunctionRecord> records;
        try { records = AdaptiveReadFunctions(module); }
        catch (InvalidDataException) { return; }
        var byName = records.ToLookup(r => r.Name, StringComparer.Ordinal);
        foreach (bool december17 in new[] { false, true })
        foreach (int profile in onlyProfile >= 0 ? new[] { onlyProfile } : new[] { AdaptiveCurrentFunctions, AdaptiveBrokenCurrentFunctions, AdaptiveIdleFrameFunctions, AdaptiveLegacyFunctions })
        {
            if (december17 && profile != AdaptiveCurrentFunctions && profile != AdaptiveIdleFrameFunctions) continue;
            var templates = AdaptiveTemplates(module.Name, profile, december17);
            AdaptiveTemplate sorted = null;
            if (module.Name == "panel" && profile == AdaptiveIdleFrameFunctions)
            {
                sorted = AdaptiveTemplates(module.Name, profile, december17, true).Single(t => t.Name == "PanelSetting.get_frame_conf");
                templates.Add(sorted);
            }
            var groups = templates.ToLookup(t => t.Name, StringComparer.Ordinal);
            foreach (int state in new[] { 0, 1 })
            {
                if (profile == AdaptiveIdleFrameFunctions && onlyProfile < 0 && state == 0) continue;
                Dictionary<string, AdaptiveTemplate> matches = new Dictionary<string, AdaptiveTemplate>(StringComparer.Ordinal);
                foreach (var group in groups)
                {
                    if (byName[group.Key].Count() != 1) break;
                    AdaptiveFunctionRecord record = byName[group.Key].Single();
                    var candidates = group.Where(t => state == 0
                        ? AdaptiveStockFunctionMatches(module.Raw, record, t)
                        : AdaptivePatchedFunctionMatches(module.Raw, record, t)).ToArray();
                    if (candidates.Length != 1) break;
                    matches.Add(group.Key, candidates[0]);
                }
                if (matches.Count != groups.Count) continue;
                module.PatchedRaw = state == 0 ? AdaptiveBuildFunctions(module.Raw, records, matches, profile == AdaptiveBrokenCurrentFunctions) : module.Raw;
                module.SortedPanel = sorted != null && matches[sorted.Name] == sorted;
                module.December17 = december17;
                module.Profile = profile;
                module.State = state;
                return;
            }
        }
    }
}
