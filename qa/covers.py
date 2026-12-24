from pathlib import Path
from PIL import Image
for sub in ('rnr_image','xyx/rnr_image','pmang_image'):
    folder=Path('/app')/sub/'album'
    folder.mkdir(parents=True,exist_ok=True)
    for i in range(801):
        Image.new('RGB',(96,96),(i*29%255,132,180)).save(folder/(str(i)+'.jpg'))
