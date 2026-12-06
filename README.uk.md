<div align="center">

<img src="docs/logo.png" alt="Movo" width="128">

# Movo

**Диктування голосом для Windows, що працює на вашому ПК**

[English](README.md) | **Українська**

[![release](https://img.shields.io/github/v/release/web-revizor/movo?label=release)](../../releases/latest)
[![build](https://img.shields.io/github/actions/workflow/status/web-revizor/movo/release.yml?label=build)](../../actions/workflows/release.yml)
[![downloads](https://img.shields.io/github/downloads/web-revizor/movo/total)](../../releases)
[![license](https://img.shields.io/github/license/web-revizor/movo)](LICENSE)
[![Windows 10 | 11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?logo=windows&logoColor=white)](#встановлення)
[![Rust](https://img.shields.io/badge/Rust-2024%20edition-000000?logo=rust&logoColor=white)](https://www.rust-lang.org/)
[![Slint](https://img.shields.io/badge/Slint-1.19-2379F4)](https://slint.dev/)
[![Velopack](https://img.shields.io/badge/Velopack-1.2-6E40C9)](https://velopack.io/)
[![windows-rs](https://img.shields.io/badge/windows--rs-0.62-0078D4)](https://github.com/microsoft/windows-rs)
[![built on tinyasr](https://img.shields.io/badge/built%20on-tinyasr-bd0078)](https://github.com/dkaraush/tinyasr)

[![Завантажити інсталятор](https://img.shields.io/badge/%D0%97%D0%B0%D0%B2%D0%B0%D0%BD%D1%82%D0%B0%D0%B6%D0%B8%D1%82%D0%B8-Setup.exe-bd0078?style=for-the-badge&logo=windows&logoColor=white)](../../releases/latest/download/movo-win-Setup.exe)
[![Завантажити портативний zip](https://img.shields.io/badge/%D0%97%D0%B0%D0%B2%D0%B0%D0%BD%D1%82%D0%B0%D0%B6%D0%B8%D1%82%D0%B8-Portable%20zip-6e6e78?style=for-the-badge&logo=windows&logoColor=white)](../../releases/latest/download/movo-win-Portable.zip)

Windows 10 або 11, 64-біт. [Усі випуски](../../releases)

</div>

Тримаєте кнопку миші чи клавішу, говорите, відпускаєте: текст вставляється там, де курсор, у будь-якій програмі. Розпізнавання працює на вашому ПК (лише процесор, без хмари й акаунтів) на [tinyasr](https://github.com/dkaraush/tinyasr), моделі мовлення, яку Telegram постачає у своєму застосунку для Android.

<div align="center">

![Індикатор запису](docs/screenshots/pill/recording.png)

</div>

## Зміст

- [Можливості](#можливості)
- [Встановлення](#встановлення)
- [Як користуватися](#як-користуватися)
- [Налаштування](#налаштування)
- [Збірка з коду](#збірка-з-коду)
- [Примітки](#примітки)
- [Подяки й ліцензія](#подяки-й-ліцензія)

## Можливості

- Працює в кожному вікні: тримаєте кнопку, говорите, відпускаєте. Короткий клік починає запис, наступний зупиняє. Esc скасовує.
- Розпізнавання йде вживу, поки ви говорите, тож текст готовий одразу після відпускання (близько 0,25 с після 20 с мовлення).
- Англійська, українська й російська (одна модель; можна кілька мов одночасно, наприклад англійська та українська). Коли мов кілька, кожне речення розпізнається тією з них, у якій модель найвпевненіша.
- Маленький індикатор запису поверх усіх вікон показує: хвилю рівня, таймер, останні рядки тексту, результат. Вона не забирає фокус і не потрапляє на знімки екрана та в демонстрацію екрана.
- Будь-яка кнопка миші чи клавіша як кнопка диктування, з Ctrl / Alt / Shift / Win або без. Програма запам'ятовує її за два натиски.
- Абзаци для довгих текстів (за бажанням), автопідсилення тихого мікрофона.
- Інтерфейс українською чи англійською (як у Windows або на ваш вибір).
- Легка: близько 75 МБ пам'яті у спокої, одна програма.

## Встановлення

Завантажте Setup.exe або портативний zip кнопками вгорі чи зі сторінки [випусків](../../releases), або [зберіть самі](#збірка-з-коду).

- **Setup.exe** встановлює для поточного користувача (права адміністратора не потрібні). Нова версія завантажується у фоні, а меню значка в треї пропонує **Оновити до …**.
- **Портативний zip**: розпакуйте куди завгодно й запустіть `movo.exe`; налаштування лежать у цій теці, оновлюється так само.
- Програма не підписана цифровим підписом, тому Windows SmartScreen може попередити під час першого запуску завантаженого файлу.

## Як користуватися

1. Запустіть `movo.exe`. Під час першого запуску відкривається вікно налаштувань і чекає на вашу кнопку: натисніть кнопку миші чи клавішу, якою хочете диктувати, і ще раз для підтвердження.
2. Поставте курсор туди, куди має потрапити текст. Тримайте кнопку, говоріть, відпустіть.
3. Значок у треї блідо-рожевий у очікуванні й малиновий (маджента) під час запису. Правий клік по ньому: Налаштування, Змінити кнопку, Вийти.

![Налаштування: кнопка](docs/screenshots/uk/button.png)

## Налаштування

У меню значка в треї оберіть **Налаштування**.

| Розділ | Що налаштовується |
|---|---|
| Кнопка | кнопка диктування; чи скасовує Esc запис |
| Текст | мова (мови) диктування, пробіл після тексту, абзаци для довгих текстів, тихий голос |
| Мікрофон | пристрій; відкривати лише під час запису |
| Індикатор | показ, місце (шість позицій, відступи від країв), розмір, прозорість, тема |
| Система | мова програми, запуск разом із Windows |

![Налаштування: текст](docs/screenshots/uk/text.png)

![Налаштування: індикатор](docs/screenshots/uk/pill.png)

Індикатор у кожному стані: запис, розпізнавання, вставлено, нічого не почуто.

![Запис](docs/screenshots/pill/recording.png)
![Розпізнавання](docs/screenshots/pill/processing.png)
![Вставлено](docs/screenshots/pill/success.png)
![Нічого не почуто](docs/screenshots/pill/failure.png)

Налаштування зберігаються в `movo.json`: для встановленої копії — у `%AppData%\Movo` (лишаються після оновлень, перевстановлення й видалення), для портативного архіву — поруч із програмою. Його пише вікно налаштувань; можна правити й вручну.

Вікна, запущені від імені адміністратора, не бачать введення звичайної програми: щоб диктувати в них, запускайте Movo теж від імені адміністратора.

## Збірка з коду

Потрібні Rust (MSVC, через rustup), Git і Windows 10 або 11.

1. `git clone https://github.com/dkaraush/tinyasr vendor/tinyasr`
2. `git -C vendor/tinyasr checkout 70dc778`, потім `git -C vendor/tinyasr apply ../tinyasr-external-vad.patch`
3. Розпакуйте (gunzip) модель `vendor\tinyasr\models\en-ru-uk.tzf.gz` у `models\en-ru-uk.tzf` (і `tinypar.tpar.gz` у `models\tinypar.tpar` для абзаців).
4. `cargo build --release -p movo`, далі запустіть `target\release\movo.exe`.

Тести: `cargo test --release`. Допоміжні скрипти лежать у `tools\` (іконки, знімки екрана, пакування); це скрипти Python 3.12, деяким потрібно `pip install -r requirements.txt`.

## Швидкість і пам'ять

Заміряно 2026-12-06 на портативній збірці: AMD Ryzen 5 5600 (6 ядер), 32 ГБ RAM, Windows 11; розпізнавання в 4 потоки (типово), голосове повідомлення українською на 46 с.

| | одна мова | дві мови (uk, en) |
|---|---|---|
| текст готовий після відпускання | 0,27 с | 0,46 с |
| увесь запис розпізнано разом | 15 с (у 3 рази швидше за мовлення) | 21 с (у 2,2 раза) |
| пам'ять під час розпізнавання | 96 МБ | 102 МБ |

| | |
|---|---|
| пам'ять у спокої | 76 МБ (55 МБ приватної) |
| movo.exe | 19 МБ |
| встановлена програма (з моделлю) | 59 МБ |
| завантаження Setup.exe | 52 МБ |

## Примітки

- Без GPU: у tinyasr є лише код для процесора, а очікування після відпускання і так займає частку секунди.
- Перші слова запису найменш певні; індикатор виділяє сірим слова, які ще можуть змінитися.

## Подяки й ліцензія

Copyright © 2026 Vitalii Nykyforenko, [Web Revizor](https://github.com/web-revizor).

Movo — вільне програмне забезпечення за ліцензією GNU GPL v3 або новішою (див. [LICENSE](LICENSE)), як і рушій, на якому воно побудоване.

- [tinyasr](https://github.com/dkaraush/tinyasr) від dkaraush (GPL-3.0): розпізнавач і його моделі, навчені на YODAS v3 (CC BY 3.0).
- [earshot](https://github.com/pykeio/earshot) (MIT / Apache-2.0): визначення мовлення ([текст ліцензії](licenses/earshot-MIT.txt)).
- [Slint](https://slint.dev) для вікон, [Velopack](https://velopack.io) для інсталятора й оновлень та Rust-крейти з `Cargo.lock`.
