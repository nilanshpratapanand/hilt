# Hilt patches to x360ce

This folder is a copy of x360ce (https://github.com/x360ce/x360ce), which is licensed under the
GNU Lesser General Public License v3.0. Hilt ships a build of this patched copy, so the patched
source is published here, in the Hilt repository, as the licence requires. Changes are marked with
`HILT:` comments.

## Changes

- `App.v4/Common/DInput/DInputHelper.Step1.UpdateDevices.cs`: a controller that is unplugged and
  plugged back in keeps its instance GUID, so x360ce kept the DirectInput object opened for the
  previous plug. That object answers "unplugged" to every read, and the controller stayed "not
  recognised" until x360ce was restarted. The device is now opened again when it comes back (or when
  its reads keep failing) and the old object is disposed one device-list pass later, so the engine
  thread never loses a device it is reading. No lock or wait was added to the engine path.
- `NuGet.config`: points package restore at nuget.org.

## Building

`tools/stage-x360ce.ps1` builds `App.v4` with Visual Studio's MSBuild and copies the result to
`%LOCALAPPDATA%\dev.nilansh.hilt\x360ce`, where Hilt's Controllers page finds it.
