Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class FinishUI {
    delegate bool Visit(IntPtr control, IntPtr param);
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent, Visit callback, IntPtr param);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr control);
    [DllImport("user32.dll")] static extern bool IsWindowEnabled(IntPtr control);
    [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr control, int msg, IntPtr param, IntPtr source);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)]
    static extern IntPtr SendMessage(IntPtr control, int msg, int param, StringBuilder text);
    public static IntPtr Find(IntPtr wizard, string label) {
        IntPtr found = IntPtr.Zero;
        EnumChildWindows(wizard, (control, unused) => {
            if (!IsWindowVisible(control)) return true;
            var text = new StringBuilder(256);
            SendMessage(control, 0x000D, text.Capacity, text);
            var caption = text.ToString().Replace("&", "").Trim();
            if (label == "" && caption.Length > 0 && caption.Length < 55)
                Console.WriteLine($"'{caption}' enabled={IsWindowEnabled(control)} checked={Checked(control)}");
            if (label == "Next" && caption.StartsWith("Next")) caption = "Next";
            if (caption != label || !IsWindowEnabled(control)) return true;
            found = control;
            return false;
        }, IntPtr.Zero);
        return found;
    }
    public static bool Checked(IntPtr control) => SendMessage(control, 0x00F0, 0, null) == (IntPtr)1;
    public static void Click(IntPtr control) {
        if (!PostMessageW(control, 0x0100, (IntPtr)32, (IntPtr)0x390001) ||
            !PostMessageW(control, 0x0101, (IntPtr)32, new IntPtr(0xc0390001L)))
            throw new InvalidOperationException("Cannot press Space on wizard control");
    }
}
'@
