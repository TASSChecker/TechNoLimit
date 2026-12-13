# Выкладывает проект на GitHub одним запуском.
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

function Run($exe, [string[]]$a) {
    & $exe @a
    if ($LASTEXITCODE -ne 0) { throw "Команда не выполнена: $exe $($a -join ' ')" }
}

try {
    Write-Host ""
    Write-Host "=== Выкладка TechNoLimitLauncher на GitHub ===" -ForegroundColor Green
    Write-Host ""

    if (-not (Get-Command git -ErrorAction SilentlyContinue)) {
        Write-Host "Git не установлен. Скачайте его: https://git-scm.com/download/win" -ForegroundColor Red
        Write-Host "Установите, затем запустите этот файл снова."
        exit 1
    }

    if (-not (Test-Path ".git")) { Run git @("init", "-b", "main") }

    # имя и почта для коммитов
    if (-not (git config user.name))  { Run git @("config", "user.name",  (Read-Host "Ваше имя для коммитов")) }
    if (-not (git config user.email)) { Run git @("config", "user.email", (Read-Host "Ваша почта (как на GitHub)")) }

    Run git @("add", "-A")
    git diff --cached --quiet
    if ($LASTEXITCODE -ne 0) { Run git @("commit", "-m", "Обновление проекта TechNoLimitLauncher") }

    $gh = Get-Command gh -ErrorAction SilentlyContinue
    $useGh = $false
    if ($gh) {
        gh auth status 2>$null
        if ($LASTEXITCODE -eq 0) {
            $ans = Read-Host "Найден GitHub CLI. Создать репозиторий автоматически? (д/н)"
            $useGh = ($ans -match '^(д|y)')
        }
    }

    if ($useGh) {
        $name = Read-Host "Название нового репозитория (например, technolimit-launcher)"
        $vis = Read-Host "Сделать приватным? (д/н)"
        $flag = if ($vis -match '^(д|y)') { "--private" } else { "--public" }
        Run gh @("repo", "create", $name, $flag, "--source", ".", "--remote", "origin", "--push")
    }
    else {
        Write-Host "Создайте на github.com ПУСТОЙ репозиторий (без README) и скопируйте его адрес."
        $url = Read-Host "Адрес репозитория (https://github.com/ник/репозиторий.git)"
        try { git remote remove origin 2>$null } catch { }
        Run git @("remote", "add", "origin", $url)
        Run git @("branch", "-M", "main")
        Run git @("push", "-u", "origin", "main")
    }

    Write-Host ""
    Write-Host "Готово! Откройте репозиторий на GitHub и перейдите во вкладку Actions: там соберётся exe." -ForegroundColor Green
}
catch {
    Write-Host ""
    Write-Host "Ошибка: $_" -ForegroundColor Red
    Write-Host "Если Git просит вход, войдите в свой аккаунт GitHub в открывшемся окне и запустите скрипт снова."
}
Write-Host ""
Read-Host "Нажмите Enter, чтобы закрыть окно"
