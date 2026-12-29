// External Windows 10+ sampler for memory.ps1. Only query page metadata:
// touching nonresident GPU shadow allocations would change the measurement.
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.IO;
using System.Linq;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class CielWorkingSet {
    [StructLayout(LayoutKind.Sequential)]
    struct Region {
        public IntPtr Base, AllocationBase;
        public uint AllocationProtect;
        // The x64 PartitionId fits in the alignment padding before RegionSize.
        public UIntPtr RegionSize;
        public uint State, Protect, Type;
    }

    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool K32QueryWorkingSet(IntPtr process, [Out] UIntPtr[] pages, uint bytes);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern UIntPtr VirtualQueryEx(IntPtr process, IntPtr address, out Region region, UIntPtr bytes);
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    static extern uint K32GetMappedFileNameW(IntPtr process, IntPtr address, StringBuilder path, uint size);

    public sealed class Bucket {
        public long PrivateBytes, ShareableBytes;
    }

    static UIntPtr[] ResidentPages(IntPtr process) {
        // PSAPI_WORKING_SET_INFORMATION begins with the number of entries.
        // K32QueryWorkingSet can report either status for a short buffer.
        const int BadLength = 24, MoreData = 234;
        for (int capacity = 65536; ; capacity = checked(capacity * 2)) {
            var pages = new UIntPtr[capacity];
            if (K32QueryWorkingSet(process, pages, checked((uint)capacity * (uint)IntPtr.Size))) {
                Array.Sort(pages, 1, checked((int)pages[0].ToUInt64()));
                return pages;
            }
            int error = Marshal.GetLastWin32Error();
            if (error != MoreData && error != BadLength) throw new Win32Exception(error);
        }
    }

    // Keep machine-specific paths and user filenames out of the report.
    static string Category(IntPtr process, Region region, StringBuilder path, HashSet<IntPtr> heaps) {
        const uint Private = 0x20000, Mapped = 0x40000, Image = 0x1000000;
        if (region.Type == Private) return heaps.Contains(region.AllocationBase) ? "ntHeap" : "anonymous";
        if (region.Type != Image && region.Type != Mapped) return "unresolved";
        path.Clear();
        uint length = K32GetMappedFileNameW(process, region.AllocationBase, path, (uint)path.Capacity);
        string name = length == 0 || length >= path.Capacity ? "" : Path.GetFileName(path.ToString()).ToLowerInvariant();
        if (region.Type == Mapped) {
            if (name.Length == 0) return "unnamedMapping";
            switch (Path.GetExtension(name)) {
                case ".ttf": case ".otf": case ".ttc": case ".otc": return "fontFile";
                default: return "dataFile";
            }
        }
        if (name.EndsWith(".exe")) return "executable";
        if (name.StartsWith("nv") || name.StartsWith("amd") || name.StartsWith("igd")) return "gpuDriverImage";
        if (name.StartsWith("d3d") || name.StartsWith("dxgi") || name.StartsWith("dxcore")) return "directXImage";
        if (name.StartsWith("mf") || name.StartsWith("msmpeg")) return "mediaImage";
        return "otherImage";
    }

    // Only procwatch/alloc-sites builds create the dump event. Read the finished
    // file exclusively and discard all paths, addresses and stacks after matching.
    static string[] HeapReport(int pid, string dir) {
        if (!EventWaitHandle.TryOpenExisting($@"Local\procwatch-alloc-sites-{pid}", out var signal))
            return Array.Empty<string>();
        using (signal) {
            if (!signal.Set()) throw new IOException("Could not request NT heap report");
        }
        string path = Path.Combine(dir, $"alloc-sites-{pid}-0.txt");
        var timer = System.Diagnostics.Stopwatch.StartNew();
        for (;;) {
            try {
                using var file = File.Open(path, FileMode.Open, FileAccess.Read, FileShare.None);
                using var reader = new StreamReader(file);
                string data = reader.ReadToEnd();
                if (!data.Contains("section nt-heaps\n")) throw new InvalidDataException("Incomplete NT heap report");
                return data.Split('\n');
            } catch (IOException e) when (timer.ElapsedMilliseconds < 5000 &&
                     (e is FileNotFoundException || (e.HResult & 0xffff) == 32)) {
                Thread.Sleep(20);
            }
        }
    }

    public sealed class Report {
        public long HeapBusyBytes;
        public int HeapCount;
        public long WriteCombinedBytes;
        public long[] LargestAnonymousBytes;
        public Dictionary<string, Bucket> Regions = new Dictionary<string, Bucket>();
    }

    public static Report Capture(IntPtr process, int pid, string dir) {
        var report = new Report();
        // Snapshot residency before the optional NT heap walk touches heap metadata.
        var pages = ResidentPages(process);
        var heapReport = HeapReport(pid, dir);
        var heaps = new HashSet<IntPtr>();
        var size = (UIntPtr)Marshal.SizeOf<Region>();
        // procwatch reports both normal heap segments and large standalone blocks.
        // Match allocation bases to count overlapping ranges exactly once.
        bool inHeaps = false;
        foreach (string line in heapReport) {
            if (line.StartsWith("section ")) inHeaps = line.TrimEnd() == "section nt-heaps";
            if (!inHeaps) continue;
            if (line.StartsWith("ntheap ")) {
                report.HeapBusyBytes += long.Parse(line.Split(' ')[3]);
                report.HeapCount++;
            }
            if (!line.StartsWith("region ") && !line.StartsWith("big ")) continue;
            var address = (IntPtr)Convert.ToUInt64(line.Split(' ')[1], 16);
            if (VirtualQueryEx(process, address, out Region heap, size) != UIntPtr.Zero)
                heaps.Add(heap.AllocationBase);
        }
        int count = checked((int)pages[0].ToUInt64());
        var path = new StringBuilder(1024);
        var anonymous = new Dictionary<IntPtr, long>();
        var allocation = IntPtr.Zero;
        bool writeCombined = false;
        ulong end = 0;
        Bucket bucket = null;
        for (int i = 1; i <= count; i++) {
            // PSAPI_WORKING_SET_BLOCK: Shared is bit 8, VirtualPage starts at bit 12.
            ulong entry = pages[i].ToUInt64();
            ulong address = (entry >> 12) * (ulong)Environment.SystemPageSize;
            if (address >= end || bucket == null) {
                if (VirtualQueryEx(process, (IntPtr)address, out Region region, size) == UIntPtr.Zero)
                    throw new Win32Exception(Marshal.GetLastWin32Error());
                end = (ulong)region.Base + region.RegionSize.ToUInt64();
                string category = Category(process, region, path, heaps);
                allocation = category == "anonymous" ? region.AllocationBase : IntPtr.Zero;
                const uint PageWriteCombine = 0x400;
                writeCombined = (region.Protect & PageWriteCombine) != 0;
                if (!report.Regions.TryGetValue(category, out bucket)) report.Regions[category] = bucket = new Bucket();
            }
            if ((entry & 0x100) != 0) {
                bucket.ShareableBytes += Environment.SystemPageSize;
                continue;
            }
            bucket.PrivateBytes += Environment.SystemPageSize;
            if (writeCombined) report.WriteCombinedBytes += Environment.SystemPageSize;
            if (allocation != IntPtr.Zero) {
                anonymous.TryGetValue(allocation, out long resident);
                anonymous[allocation] = resident + Environment.SystemPageSize;
            }
        }
        report.LargestAnonymousBytes = anonymous.Values.OrderByDescending(n => n).Take(10).ToArray();
        return report;
    }
}
