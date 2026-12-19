# Install the selected offline workers without changing Kandinsky or system Python.
param([ValidateSet('seedvr2','hypir','flashvsr_plus','recavsr')][string[]]$Models = @('seedvr2','hypir','flashvsr_plus','recavsr'))
$ErrorActionPreference = 'Stop'
$env:UV_CONCURRENT_DOWNLOADS = $env:UV_CONCURRENT_BUILDS = $env:UV_CONCURRENT_INSTALLS = '1'
$env:OMP_NUM_THREADS = $env:MKL_NUM_THREADS = $env:OPENBLAS_NUM_THREADS = '1'
$torch = 'https://download-r2.pytorch.org/whl/cu128/torch-2.11.0%2Bcu128-cp313-cp313-win_amd64.whl#sha256=6f367e62fd81b75cdf23ca4b75ced834d2db2cf98d1588ac935bde345de9de23'
$vision = 'https://download-r2.pytorch.org/whl/cu128/torchvision-0.26.0%2Bcu128-cp313-cp313-win_amd64.whl#sha256=0232cb219927a52d6c98ff202f32d1cdf4802c2195a85fc1f1a0c1b0b4983a4d'
$common = @($torch,'numpy==2.2.6','pillow==11.3.0','safetensors==0.8.0','einops==0.8.1','opencv-python-headless==4.12.0.88','tqdm==4.67.1')
$sources = @{
    seedvr2 = @('numz/ComfyUI-SeedVR2_VideoUpscaler', 'f7362118d67db1045f4374428a0f5c814c7d0b7a', 'F12C9A0219E5F799BFE6341BDDB53275EE3F7EADC1BCD79E271D0FC0C719B662')
    hypir = @('XPixelGroup/HYPIR', 'b61d107c6cef38f01a93c7833558869731cfa8c1', 'B9C8C8B12B1B544DAB704AE7A71E0D560F346F939124FD175560485C18662E5D')
    flashvsr_plus = @('OpenImagingLab/FlashVSR_Plus', 'b515ffc6dba57fdc9ad84c66cadd87d05f27590a', 'F67FB7632222063CD490A8EF1A359F2F7828A06E6F8B67CA7BB95A6D636BC3AD')
    recavsr = @('kopperx/ReCaVSR', '304b01ea0a02e3510e93a0f136c2be76727f437c', '6308B8C0E61C30C5628215D63BDFD191A82481561C9B9D31BF96E64117008C39')
}
$packages = @{
    seedvr2 = @($vision,'psutil==7.0.0','omegaconf==2.3.0','diffusers==0.37.1','peft==0.17.1','transformers==4.56.2','rotary-embedding-torch==0.8.9','gguf==0.17.1','matplotlib==3.10.3','accelerate==1.10.1')
    hypir = @($vision,'diffusers==0.32.2','transformers==4.49.0','peft==0.14.0','accelerate==1.4.0','omegaconf==2.3.0')
    flashvsr_plus = @('huggingface-hub==0.36.0','imageio==2.37.0','imageio-ffmpeg==0.6.0')
    recavsr = @('triton-windows==3.6.0.post26','diffusers==0.37.1','av==17.0.0')
}
$imports = @{
    seedvr2 = 'import inference_cli'
    hypir = 'from HYPIR.enhancer.sd2 import SD2Enhancer'
    flashvsr_plus = 'from inference import build_inference_pipeline'
    recavsr = "os.environ['CUDA_PATH']=sys.argv[2]+'/triton/backends/nvidia'; from recavsr_infer.runtime.transformer import TransformerSession; from recavsr_infer.runtime.flashdecoder import decode_block"
}
foreach ($id in $Models) {
    $repo, $revision, $sha = $sources[$id]
    $root = Join-Path $env:LOCALAPPDATA "com.shadowencoder.app\$id-runtime-313"
    $python = Join-Path $root 'Scripts\python.exe'
    if (!(Test-Path -LiteralPath $python)) {
        uv venv --python 3.13 $root
        if ($LASTEXITCODE) { throw 'Cannot create Python 3.13 environment' }
    }
    $archive = Join-Path $env:TEMP "$id-$revision.zip"
    if (!(Test-Path -LiteralPath $archive)) {
        curl.exe -qfsSL --proto '=https' --retry 2 "https://codeload.github.com/$repo/zip/$revision" -o $archive
        if ($LASTEXITCODE) { throw "$id download failed" }
    }
    if ((Get-FileHash -LiteralPath $archive).Hash -ne $sha) { throw "Invalid archive: $archive" }
    $source = Join-Path $root "source-$revision"
    New-Item -ItemType Directory -Force $source | Out-Null
    tar.exe -xf $archive --strip-components 1 -C $source
    if ($LASTEXITCODE) { throw "$id extraction failed" }
    $deps = $common + $packages[$id]
    uv pip install --python $python @deps
    if ($LASTEXITCODE) { throw "$id installation failed" }
    uv pip check --python $python
    if ($LASTEXITCODE) { throw "$id dependencies incomplete" }
    $check = "import os,sys; os.environ['PYTORCH_CUDA_ALLOC_CONF']='backend:native'; sys.path[:0]=sys.argv[1:3]; import torch, cv2; " + $imports[$id]
    & $python -I -S -X utf8 -c $check $source (Join-Path $root 'Lib\site-packages')
    if ($LASTEXITCODE) { throw "$id import failed" }
    Set-Content -LiteralPath (Join-Path $root 'ready') -Value $revision -Encoding ascii
    Write-Host "$id installed"
}
