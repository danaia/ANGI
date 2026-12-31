#!/bin/sh
# Start the locally built llama.cpp server with the CUDA libraries it was linked against.
data=/var/lib/agx-data
cuda=$data/build-venv/lib/python3.14/site-packages/nvidia/cu13/lib
export LD_LIBRARY_PATH="$cuda:/usr/local/cuda-13.2/lib:/usr/lib:$data/angi-sdk/sysroot/usr/lib"
exec "$data/llama.cpp/build-cuda/bin/llama-server" "$@"
