#!/usr/bin/env bash
# Exercise the same buffers, damage sequence and viewport sizes in both modes.
set -euo pipefail
probe=${1:?usage: test-vulkan-surfaces.sh BouchaudSurfaceTest}
: "${VK_DRIVER_FILES:?select the test Vulkan ICD}"
test -f "$VK_DRIVER_FILES"
VK_DRIVER_FILES=/dev/null "$probe" cpu
BOUCHAUD_SKIA_PARTIAL_READBACK=1 "$probe" vulkan retry
for pair in 1 2 3 4; do
    modes=(full partial)
    if ((pair % 2 == 0)); then modes=(partial full); fi
    for mode in "${modes[@]}"; do
        printf 'pair=%d mode=%s\n' "$pair" "$mode"
        if [[ $mode == partial ]]; then
            BOUCHAUD_SKIA_PARTIAL_READBACK=1 "$probe" vulkan
        else
            env -u BOUCHAUD_SKIA_PARTIAL_READBACK "$probe" vulkan
        fi
    done
done
