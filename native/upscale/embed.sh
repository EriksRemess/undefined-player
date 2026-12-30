#!/bin/sh
# Embed the GLSL sources in the Linux renderer for both Cargo and native tests.
set -eu
for shader in fsr_easu fsr_rcas nis deblock; do
    printf 'static const char %s_glsl[] =\n' "$shader"
    sed 's/\\/\\\\/g; s/"/\\"/g; s/^/"/; s/$/\\n"/' "native/upscale/$shader.glsl"
    printf ';\n'
done
