# 首页展示素材

这些素材使用 v0.3.6 的前端 HTML、CSS、SVG 材质与 WebGL 水纹引擎渲染。额度、重置机会和工作区背景均为演示内容，不包含真实账号信息。工作区为示意布局，不是 Codex 客户端截图。

| 文件 | 内容 | 尺寸 |
| --- | --- | --- |
| `hero.png` | 侧栏徽章与展开详情的使用场景 | 2560 × 1320 |
| `interaction.gif` | 悬停展开、水纹交互、移开收起 | 960 × 580 |
| `themes.png` | 冰澜、暖雾、跟随系统明暗外观 | 2560 × 1880 |
| `details.png` | 双额度、重置机会明细与置顶胶囊 | 2560 × 1440 |

在仓库根目录执行 `node tools/readme-showcase.cjs` 生成独立展示页面。生成位置为 `CodexBadge.Tauri/artifacts/readme-showcase/`，同时保存渲染输入文件的 SHA-256；不修改产品代码，也不读取登录凭据或调用真实兑换接口。

打开输出 URL，分别使用 `?mode=hero`、`?mode=themes`、`?mode=details` 和 `?mode=motion`。静态图按 1280 CSS 像素宽、2 倍像素比截图；高度依次为 660、940、720。动图使用 960 × 580、1 倍像素比，录制真实鼠标移动和水纹响应；展示页仅模拟原生窗口的展开与收起，不构成原生交互验收。

录屏以 30 fps 保存，再用 FFmpeg 转为 15 fps 循环 GIF。示例：

```powershell
ffmpeg -i interaction.webm -filter_complex "[0:v]fps=15,scale=960:-1:flags=lanczos,split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=3:diff_mode=rectangle" -loop 0 interaction.gif
```

中英文首页共用这些图片；产品界面目前为中文。
