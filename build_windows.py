"""Build the Windows desktop client and plugin from a clean, trusted Python environment."""
from pathlib import Path
from tempfile import TemporaryDirectory
import subprocess
import sys
import zipfile

root = Path(__file__).resolve().parent
plugin = root / 'plugins' / 'sales-pipeline'
output = Path(sys.argv[1]).resolve()
output.mkdir(parents=True, exist_ok=True)
with TemporaryDirectory() as tmp:
    # workflow.py is our local module, not the unrelated PyPI package with a metadata hook.
    (Path(tmp)/'hook-workflow.py').write_text('# No extra imports required.\n')
    cmd = [sys.executable, '-m', 'PyInstaller', '--onefile', '--clean', '--noconfirm',
           '--additional-hooks-dir',tmp,
           '--hide-console', 'hide-early', '--name', 'SalesPipeline', '--log-level', 'WARN',
           '--distpath', str(output), '--workpath', tmp, '--specpath', tmp]
    for folder in ('templates', 'web'):
        cmd.extend(['--add-data', f'{plugin/folder}:{folder}'])
    subprocess.run([*cmd, str(plugin/'sales.py')], cwd=tmp, check=True)
    binary = output/'SalesPipeline.exe'
    files = subprocess.check_output(['git','ls-files','--cached','--others','--exclude-standard',
        '--','.agents','.claude-plugin','plugins','README.md','DESIGN.md','crm-preview.png'],cwd=root,text=True)
    with zipfile.ZipFile(output/'sales-pipeline-windows.zip','w',compression=zipfile.ZIP_DEFLATED) as archive:
        for name in files.splitlines():
            path = root/name
            if path.suffix not in ('.json','.py','.css','.js','.md','.html','.png') or path.is_symlink():
                raise ValueError(f'Unexpected distribution file {name}')
            archive.write(path,name)
        archive.write(binary,'plugins/sales-pipeline/SalesPipeline.exe')
