# 原生柔白玻璃材质

panel.bgra 来自当前 web/assets/glass/panel.svg，512×320，九宫格源切片64。格式为自顶向下、预乘BGRA，无需运行时解码或新增依赖。源四角完全透明，中心alpha约190/255；RGB已预乘，不能再先铺冰蓝底或重复预乘。

popup_material.rs按九宫格切片对源预乘BGRA做像素面积采样，再以1:1 DIB复制填充已有矩形。颜色与alpha使用相同覆盖权重，不跨切片取样，保留缩小后圆角的部分透明覆盖。不能改用COLORONCOLOR最近邻（会丢失边缘覆盖）或HALFTONE（在真实32位DIB上不保留合法预乘alpha）。

popup.rs在冰澜下将背景和GDI文字/hover分开合成：黑白两次前景绘制恢复覆盖率，再over到背景，保证文字不随半透明底一起变淡。源透明区域保持透明，素材轮廓决定透明边缘。普通主题维持原几何圆角与单次GDI路径。

保持窗口尺寸、定位、DPI、命中与业务状态不变。相关测试覆盖五档DPI、四种解析色板、透明角、文字、hover、合法预乘，以及真实DIB圆角面积覆盖与最近邻/HALFTONE对照。局部绘制耗时可用ignored测试measure_area_sampled_menu_and_hint_draws测量，debug结果不代表release性能。
