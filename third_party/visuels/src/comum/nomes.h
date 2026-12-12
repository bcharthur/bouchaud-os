#pragma once
// Nomes dos executáveis do projeto (em inglês, prefixo Sequoia). O Gerenciador de Tarefas mostra a
// descrição e o ícone de cada um (recursos gerados por tools\recursos.ps1 no build.cmd).
// Os nomes antigos (Shell.exe, Arquivos.exe...) só aparecem onde é preciso reconhecer processos velhos.
#define EXE_SHELL        L"BouchaudVisuelsShell.exe"            // antes Shell.exe
#define EXE_FINDER       L"BouchaudVisuelsFinder.exe"           // antes Arquivos.exe
#define EXE_SETTINGS     L"BouchaudVisuelsSettings.exe"         // antes Ajustes.exe
#define EXE_MONITOR      L"BouchaudVisuelsActivityMonitor.exe"  // antes MonitorAtividade.exe
#define EXE_TERMINAL     L"BouchaudVisuelsTerminal.exe"         // antes Terminal.exe
#define EXE_CALCULATOR   L"BouchaudVisuelsCalculator.exe"       // antes Calculadora.exe
#define EXE_NOTES        L"BouchaudVisuelsNotes.exe"            // antes Notas.exe
#define EXE_SCREENSHOT   L"BouchaudVisuelsScreenshot.exe"       // Captura de Tela (Win+Shift+3/4/5)
#define EXE_PREVIEW      L"BouchaudVisuelsPreview.exe"          // Pré-Visualização (imagens e PDF)
#define EXE_REMINDERS    L"BouchaudVisuelsReminders.exe"        // Lembretes
#define EXE_CALENDAR     L"BouchaudVisuelsCalendar.exe"         // Calendário
#define EXE_TEXTEDIT     L"BouchaudVisuelsTextEdit.exe"         // TextEdit
#define EXE_CLOCK        L"BouchaudVisuelsClock.exe"            // Relógio
#define EXE_WEATHER      L"BouchaudVisuelsWeather.exe"          // Clima
#define EXE_CONTACTS     L"BouchaudVisuelsContacts.exe"         // Contatos
#define EXE_PHOTOS       L"BouchaudVisuelsPhotos.exe"           // Fotos
#define EXE_TIMEMACHINE  L"BouchaudVisuelsTimeMachine.exe"      // Time Machine
#define EXE_MUSIC        L"BouchaudVisuelsMusic.exe"            // Música
#define EXE_QUICKTIME    L"BouchaudVisuelsQuickTime.exe"        // QuickTime Player
#define EXE_FORCEQUIT    L"BouchaudVisuelsForceQuit.exe"        // Forçar Encerrar Aplicativos (Ctrl+Alt+Esc)
#define EXE_TITLEBARS    L"BouchaudVisuelsTitleBars.exe"         // só as barras de título do Mac, sem o Shell (src	itulos)
#define DLL_WINDOW       L"BouchaudVisuelsWindow.dll"          // antes MacJanela.dll
#define DLL_WINDOW32     L"BouchaudVisuelsWindow32.dll"         // antes MacJanela32.dll
#define DLL_GANCHO       L"BouchaudVisuelsGancho.dll"           // a carregadora fixa do gancho (src\janelas\gancho.cpp)
#define DLL_GANCHO32     L"BouchaudVisuelsGancho32.dll"
// (BouchaudVisuelsWindow32Host.exe saiu no build-12: o hospedeiro de 32 bits agora é o rundll32 do Windows)
