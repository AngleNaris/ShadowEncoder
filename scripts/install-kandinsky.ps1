# Optional ImageSR environment. Run from PowerShell with uv installed.
$ErrorActionPreference = 'Stop'
$runtime = Join-Path $env:LOCALAPPDATA 'com.shadowencoder.app\kandinsky-runtime-313'
$python = Join-Path $runtime 'Scripts\python.exe'
$env:UV_CONCURRENT_DOWNLOADS = '1'
$env:UV_CONCURRENT_BUILDS = '1'
$env:UV_CONCURRENT_INSTALLS = '1'
$env:OMP_NUM_THREADS = '1'
if (!(Test-Path -LiteralPath $python)) {
    uv venv --python 3.13 $runtime
    if ($LASTEXITCODE) { throw 'Python 3.13 environment setup failed' }
}
$torch = 'https://download-r2.pytorch.org/whl/cu128/torch-2.11.0%2Bcu128-cp313-cp313-win_amd64.whl#sha256=6f367e62fd81b75cdf23ca4b75ced834d2db2cf98d1588ac935bde345de9de23'
$package = 'https://codeload.github.com/kandinskylab/kandinsky-image-sr/zip/908daa1a26cf942b1ecb06a0b02cab5776e39bb6'
$archive = Join-Path $env:TEMP 'kandinsky-image-sr-908daa1a.zip'
$hash = '9375a14eca8f2f5c2a57fa3c13b0e39140fd21c358f3689716785a9f7eaccf96'
if (!(Test-Path -LiteralPath $archive)) {
    curl.exe -q -fsSL --proto '=https' --retry 2 $package -o $archive
    if ($LASTEXITCODE) { throw 'ImageSR download failed' }
}
if ((Get-FileHash -LiteralPath $archive).Hash -ne $hash) { throw "Invalid ImageSR archive: $archive" }
if (Test-Path -LiteralPath (Join-Path $runtime 'Lib\site-packages\torch-2.11.0+cu128.dist-info')) {
    $torch = 'torch==2.11.0+cu128'
}
uv pip install --python $python $torch $archive 'diffusers==0.43.0' 'transformers==5.24.1' 'accelerate==1.16.0' 'huggingface-hub==1.33.0' 'safetensors==0.8.0'
if ($LASTEXITCODE) { throw 'ImageSR package installation failed' }
uv pip check --python $python
if ($LASTEXITCODE) { throw 'Incompatible dependencies' }
& $python -I -c "import torch, kandinsky_image_sr; assert torch.cuda.is_available() and torch.cuda.is_bf16_supported(including_emulation=False), 'CUDA BF16 required'; print(torch.cuda.get_device_name())"
if ($LASTEXITCODE) { throw 'ImageSR CUDA check failed' }
Write-Host 'Kandinsky environment ready. Download the ImageSR weights in Model Manager.'
