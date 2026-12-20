; NSIS 安装钩子（tauri.conf.json → bundle.windows.nsis.installerHooks）。
;
; 迁移：正式发布的 v2.0.0 起 productName 为中文名，同名版本之间 NSIS 照常覆盖升级。
; 早于此的测试包用的是 "qlit-yangcheng-helper"，NSIS 卸载注册表键 (Uninstall\${PRODUCTNAME})
; 与默认安装目录不同，新安装包认不出它，会并存两份（两个开始菜单图标、单实例互相抢占）。
; 机器上存在该英文名安装时，安装前静默卸载它（不存在则什么都不做）：
; - 不传 /DELETEAPPDATA：Tauri 卸载器在该参数缺省时保留应用数据（数据目录按 identifier，未变）；
; - 不传 /UPDATE：旧的开始菜单/桌面快捷方式一并清掉；
; - 只处理当前用户安装（HKCU）：旧版 installMode 为 currentUser；整机安装需要提权，这里不碰。

!include LogicLib.nsh

!ifndef QLIT_LEGACY_UNINSTKEY
  !define QLIT_LEGACY_UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\qlit-yangcheng-helper"
!endif

; 去掉注册表值首尾的英文双引号（UninstallString / InstallLocation 均带引号写入）。
!macro QLIT_UNQUOTE VAR
  StrCpy $R6 ${VAR} 1
  ${If} $R6 == '"'
    StrCpy ${VAR} ${VAR} "" 1
  ${EndIf}
  StrCpy $R6 ${VAR} 1 -1
  ${If} $R6 == '"'
    StrCpy ${VAR} ${VAR} -1
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREINSTALL
  Push $R6
  Push $R7
  Push $R8
  Push $R9
  ReadRegStr $R8 HKCU "${QLIT_LEGACY_UNINSTKEY}" "UninstallString"
  ${If} $R8 != ""
    ReadRegStr $R9 HKCU "${QLIT_LEGACY_UNINSTKEY}" "InstallLocation"
    !insertmacro QLIT_UNQUOTE $R8
    !insertmacro QLIT_UNQUOTE $R9
    ${If} $R9 == ""
      ; 旧键缺少安装位置时取卸载程序所在目录。
      StrCpy $R9 $R8
      Push $R9
      Call QlitParentDir
      Pop $R9
    ${EndIf}
    ${If} ${FileExists} "$R8"
      DetailPrint "正在移除旧版本（qlit-yangcheng-helper）：$R9"
      ; _?= 让 NSIS 卸载器同步执行（否则它复制到临时目录后立即返回），必须放在最后且不加引号。
      ExecWait '"$R8" /S _?=$R9' $R7
      ${If} $R7 == 0
        ; _?= 模式下卸载器不会删除自身与安装目录，这里补删（RMDir 非递归，目录非空则保留）。
        Delete "$R8"
        RMDir "$R9"
      ${Else}
        DetailPrint "旧版本卸载程序返回 $R7，已跳过（不影响本次安装）"
      ${EndIf}
    ${Else}
      ; 卸载程序已不存在（目录被手动删除）：只清理残留的卸载项。
      DetailPrint "清理旧版本残留的卸载项"
      DeleteRegKey HKCU "${QLIT_LEGACY_UNINSTKEY}"
    ${EndIf}
  ${EndIf}
  Pop $R9
  Pop $R8
  Pop $R7
  Pop $R6
!macroend

; 取路径的父目录（栈传参：Push 路径 → Call → Pop 结果）。
Function QlitParentDir
  Exch $0
  Push $1
  Push $2
  StrLen $1 $0
  ${DoUntil} $1 <= 0
    IntOp $1 $1 - 1
    StrCpy $2 $0 1 $1
    ${If} $2 == "\"
      StrCpy $0 $0 $1
      ${Break}
    ${EndIf}
  ${Loop}
  Pop $2
  Pop $1
  Exch $0
FunctionEnd
