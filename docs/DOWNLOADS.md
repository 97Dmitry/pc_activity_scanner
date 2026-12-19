# PC Activity Scanner — портативные сборки

[Релизы и контрольные суммы](https://github.com/97Dmitry/pc_activity_scanner/releases/latest) ·
[Документация](https://github.com/97Dmitry/pc_activity_scanner#readme)

## Windows 11 x64

Форматы: отдельный EXE и ZIP с `pc_activity_scanner.exe`, лицензией и описанием версии.
Установка не требуется. Бинарники не подписаны.

**Трафик по приложениям.** В разделе «Настройки → Трафик» включается отдельный
сборщик ETW с подтверждением UAC. Интерфейс работает с правами пользователя.
Общая скорость сети доступна независимо от ETW.

**Автозапуск.** Обычный режим действует для текущего пользователя. Режим
с повышенными правами использует защищённую копию EXE. После обновления
этот режим необходимо настроить заново из новой версии. Старые защищённые
копии сохраняются. Автоматического обновления нет.

## Linux x86_64

Форматы: отдельный бинарник и архив `tar.gz` с исполняемым файлом
`pc-activity-scanner`. Требуется графический сеанс X11 или Wayland.
Для отдельного бинарника необходим атрибут исполнения (`chmod +x`).

Зависимости для Ubuntu / Kubuntu:

```bash
sudo apt update
sudo apt install libx11-6 libxcb-render0 libxcb-shape0 libxcb-xfixes0 libxkbcommon0 libwayland-client0 libgl1 libegl1 libxcursor1 libxi6 libxrandr2 libxkbcommon-x11-0
```

### Трафик отдельных процессов на Linux

Для сбора трафика по процессам нужны NetHogs, Polkit и системная копия
программы. Исполняемый файл и все родительские каталоги должны принадлежать
`root` и быть защищены от записи другими пользователями.

Установка из распакованного архива на Ubuntu / Kubuntu:

```bash
sudo apt install nethogs policykit-1
sudo install -D -o root -g root -m 0755 ./pc-activity-scanner /usr/local/bin/pc-activity-scanner
```

Системная копия запускается командой `pc-activity-scanner` без `sudo`.
В разделе «Настройки → Трафик» Polkit запрашивает права только для сборщика.

## Проверка файлов

`SHA256SUMS.txt` содержит контрольные суммы архивов и отдельных бинарников
конкретного релиза. Команды для расчёта SHA-256: `Get-FileHash <файл> -Algorithm SHA256`
в PowerShell и `sha256sum <файл>` в Linux. Контрольная сумма подтверждает
целостность файла, но не заменяет подпись издателя.
