#!/bin/sh
# Build the launcher on Linux with Mono's mcs, for Windows (.NET Framework 4.x).
#
# Needs the .NET *reference* assemblies (apt: mono-devel -> /usr/lib/mono/4.5-api).
# Plain `mcs Launcher.cs` links against Mono's own implementation assemblies and
# silently picks Mono-only overloads (string.Trim(char), Split(char, options),
# StringBuilder.AppendFormat(IFormatProvider, ...)). Those do not exist in the
# Windows .NET Framework: the exe dies at startup with MissingMethodException
# (0x80131513) before any window or log appears.
set -e
here=$(cd "$(dirname "$0")/.." && pwd)
api=${MONO_API:-/usr/lib/mono/4.5-api}
out=${1:-$here/target/Foxydillo.exe}
mkdir -p "$(dirname "$out")"
mcs -nologo -noconfig -nostdlib+ -target:winexe -platform:x64 -optimize+ \
  -lib:"$api" -r:mscorlib.dll -r:System.dll -r:System.Core.dll \
  -r:System.Drawing.dll -r:System.Windows.Forms.dll \
  -out:"$out" "$here/launcher/Launcher.cs"
echo "built $out"
