using System;
using System.Runtime.InteropServices;

// Master volume of the default playback device through the Windows Core Audio endpoint interface.
internal static class Volume
{
    [ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")]
    class MMDeviceEnumeratorCom
    {
    }
    [ComImport, Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMMDeviceEnumerator
    {
        void EnumAudioEndpoints(int dataFlow, int stateMask, out IntPtr devices);
        void GetDefaultAudioEndpoint(int dataFlow, int role, out IMMDevice endpoint);
    }
    [ComImport, Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IMMDevice
    {
        void Activate(ref Guid iid, int clsCtx, IntPtr activationParams,
                      [MarshalAs(UnmanagedType.IUnknown)] out object iface);
    }
    [ComImport, Guid("5CDF2C82-841E-4546-9722-0CF74078229A"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IAudioEndpointVolume
    {
        void RegisterControlChangeNotify(IntPtr notify);
        void UnregisterControlChangeNotify(IntPtr notify);
        void GetChannelCount(out uint count);
        void SetMasterVolumeLevel(float level, ref Guid context);
        void SetMasterVolumeLevelScalar(float level, ref Guid context);
        void GetMasterVolumeLevel(out float level);
        void GetMasterVolumeLevelScalar(out float level);
        void SetChannelVolumeLevel(uint channel, float level, ref Guid context);
        void SetChannelVolumeLevelScalar(uint channel, float level, ref Guid context);
        void GetChannelVolumeLevel(uint channel, out float level);
        void GetChannelVolumeLevelScalar(uint channel, out float level);
        void SetMute([MarshalAs(UnmanagedType.Bool)] bool mute, ref Guid context);
        void GetMute([MarshalAs(UnmanagedType.Bool)] out bool mute);
    }
    [ComImport, Guid("C02216F6-8C67-4B5B-9D00-D008E73E0064"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    interface IAudioMeterInformation
    {
        void GetPeakValue(out float peak);
        void GetMeteringChannelCount(out uint count);
        void GetChannelsPeakValues(uint count, [Out] float[] values);
        void QueryHardwareSupport(out uint mask);
    }
    static IAudioMeterInformation meter;
    static DateTime meterAt;
    /// Current loudness (0..1) of whatever the default output is playing; 0 when it cannot be read.
    internal static float Peak()
    {
        try
        {
            if (meter == null || (DateTime.UtcNow - meterAt).TotalSeconds > 8)
            {
                var enumerator = (IMMDeviceEnumerator)new MMDeviceEnumeratorCom();
                IMMDevice device;
                enumerator.GetDefaultAudioEndpoint(0, 1, out device);
                var iid = new Guid("C02216F6-8C67-4B5B-9D00-D008E73E0064");
                object o;
                device.Activate(ref iid, 23, IntPtr.Zero, out o);
                meter = (IAudioMeterInformation)o;
                meterAt = DateTime.UtcNow;
            }
            float v;
            meter.GetPeakValue(out v);
            return v;
        }
        catch
        {
            meter = null;
            return 0f;
        }
    }
    static IAudioEndpointVolume Endpoint()
    {
        var enumerator = (IMMDeviceEnumerator)new MMDeviceEnumeratorCom();
        IMMDevice device;
        enumerator.GetDefaultAudioEndpoint(0, 1, out device);
        var iid = new Guid("5CDF2C82-841E-4546-9722-0CF74078229A");
        object endpoint;
        device.Activate(ref iid, 23, IntPtr.Zero, out endpoint);
        return (IAudioEndpointVolume)endpoint;
    }
    /// False when there is no playback device or Windows refuses; callers then fall back to media keys.
    internal static bool TryGet(out float level, out bool muted)
    {
        level = 0;
        muted = false;
        try
        {
            var e = Endpoint();
            e.GetMasterVolumeLevelScalar(out level);
            e.GetMute(out muted);
            return true;
        }
        catch
        {
            return false;
        }
    }
    internal static bool SetLevel(float level)
    {
        try
        {
            var none = Guid.Empty;
            Endpoint().SetMasterVolumeLevelScalar(Math.Max(0f, Math.Min(1f, level)), ref none);
            return true;
        }
        catch
        {
            return false;
        }
    }
    internal static bool SetMuted(bool mute)
    {
        try
        {
            var none = Guid.Empty;
            Endpoint().SetMute(mute, ref none);
            return true;
        }
        catch
        {
            return false;
        }
    }
}
