# Сообщения нативного интерфейса. Идентификаторы и имена переменных не переводятся.
# Пользовательские значения, пути, идентификаторы протокола и машинный вывод не переводятся.

-brand-name = Sniptale
sandbox-title = { -brand-name } — Песочница нативных компонентов · { $version }
sandbox-heading = { -brand-name } / Компоненты
sandbox-description = Нативный образец · данные в памяти · без захвата и записи настроек
sandbox-theme-label = Тема
sandbox-language-label = Язык
theme-light = Светлая
theme-dark = Тёмная
theme-contrast = Системные контрастные цвета
theme-change-failed = Не удалось изменить тему. Предыдущая тема сохранена. Попробуйте ещё раз.
language-system = Язык системы
navigation-capture = Захват
navigation-video = Видео
command-capture-fixture = Захват (образец)
command-secondary = Образец меню…
command-reset-counter = Сбросить счётчик
commands-heading = Команды · нейтральная иерархия
values-heading = Черновик настроек
field-include-cursor = Показывать курсор
field-pending-fixture = Имитировать выполнение действия
field-save-folder-fixture = Папка сохранения (пример)
field-hotkey-specimen = Сочетание · Escape отменяет; Delete очищает
shortcut-press = Нажмите сочетание…
shortcut-accepted = Сочетание сохранено в памяти. Глобальное сочетание не зарегистрировано.
shortcut-cancelled = Ввод отменён. Прежнее значение сохранено.
shortcut-cleared = Сочетание очищено в образце.
shortcut-unset = Задать сочетание…
shortcut-invalid = Добавьте Ctrl, Shift, Alt или Win к букве или цифре.
shortcut-conflict = Ctrl+Shift+V зарезервировано в образце. Выберите другое сочетание.
feedback-ready = Готово. Проверьте Tab, пробел, нажатие, перетаскивание и смену темы.
feedback-counter-reset = Готово. Счётчик сброшен.
feedback-capture-selected = Выбран раздел захвата.
feedback-video-selected = Выбран раздел видео.
feedback-activation-count =
    { $count ->
        [one] Выполнено { $count } действие. Образец не захватывал медиа.
        [few] Выполнено { $count } действия. Образец не захватывал медиа.
       *[many] Выполнено { $count } действий. Образец не захватывал медиа.
    }
sandbox-footer = { $version } · { $locale } · образец нативных компонентов · docs/design/foundations.md

menu-mode = Режим
menu-local = Локальный захват
menu-browser = Назначение в браузере (образец)
menu-unavailable = Недоступно в образце
menu-selected = Пункт меню выбран. Команда приложению не отправлена.
menu-cancelled = Меню закрыто. Команда приложению не отправлена.

panel-all-screens = Все экраны
panel-busy = Выполняется захват. Подождите.
panel-capture = Сделать скриншот
panel-discard = Удалить запись
panel-finalizing = Сохранение записи…
panel-menu = Другие действия
panel-pause = Пауза
panel-paused = Запись приостановлена
panel-preparing = Подготовка записи…
panel-ready = Всё готово к захвату
panel-record = Начать запись
panel-recording = Идёт запись
panel-region = Область
panel-resume = Продолжить
panel-screen = Текущий экран
panel-screenshot = Скриншот
panel-select-region = Выделите область и отпустите кнопку мыши для захвата. Esc отменяет выбор.
panel-select-window = Будет захвачено окно, которое было активно до открытия панели.
panel-settings = Настройки
panel-stop = Остановить и сохранить
panel-target-label = Область захвата
panel-unavailable = Захват недоступен. Проверьте папку сохранения в настройках.
panel-video = Видео
panel-window = Активное окно

sandbox-scene-label = Просмотр
sandbox-scene-components = Компоненты
sandbox-scene-capture-panel = Панель захвата

panel-screenshot-done = Скриншот готов (предпросмотр).
panel-saved = Запись сохранена (предпросмотр).
panel-discarded = Запись отменена (предпросмотр).

choice-unavailable = { $label } (недоступно)
encoder-prefer = Предпочитать аппаратный
encoder-software = Программный
feedback-appearance-failed = Не удалось сохранить оформление. Предыдущая настройка сохранена.
feedback-audio-unavailable = Этот источник звука недоступен. Выберите другой.
feedback-hotkey-unavailable = Это сочетание недоступно. Выберите другое.
feedback-microphone-unavailable = Выбранный микрофон недоступен. Выберите другое устройство или обновите список.
feedback-recording-busy = Остановите запись перед применением изменений.
feedback-save-failed = Не удалось сохранить изменения. Продолжите редактирование и повторите попытку.
feedback-shortcut-conflict = Выберите другое сочетание. Оно уже назначено действию «{ $action }».
microphone-name = { $status ->
    [default] { $name } (по умолчанию)
    [unavailable] { $name } (недоступен)
    [default-unavailable] { $name } (по умолчанию, недоступен)
   *[available] { $name }
    }
option-automatic = Автоматически
quality-balanced = Сбалансированное
quality-high = Высокое
quality-low = Низкое
quality-ultra = Максимальное
settings-apply = Применить
settings-apply-extension = Перейти в режим расширения
settings-apply-manual = Сохранить и включить локальный захват
settings-ask-destination = Спрашивать, что делать после захвата
settings-audio = Звук
settings-audio-description = Выберите, какие звуки записывать.
settings-audio-microphone = Микрофон
settings-audio-mixed = Системный звук и микрофон
settings-audio-quality = Битрейт звука
settings-audio-source = Источник
settings-audio-system = Системный звук
settings-cancel = Отмена
settings-capture = Захват
settings-change-folder = Изменить папку…
settings-choose-local-folder = Выбрать локальную папку…
settings-delivery = Куда отправлять результаты
settings-description = Захват, запись и сочетания клавиш
settings-device-default = Системное устройство
settings-device-missing = Ранее выбранный микрофон (недоступен)
settings-dirty-description = Изменения ещё не применены. Продолжите редактирование или сбросьте их.
settings-discard = Сбросить изменения
settings-duration = Максимальная длительность
settings-encoder = Кодировщик
settings-extension-description = Новые снимки и записи будут использовать настройки подключённого расширения браузера.
settings-extension-note = В режиме расширения локальные сочетания клавиш отключены.
settings-extension-title = Перейти в режим расширения?
settings-frame-rate = Частота кадров
settings-heading = Настройки
settings-keep-editing = Продолжить редактирование
settings-local-description = Сохраняйте результаты на компьютере, даже когда браузер закрыт.
settings-local-folder = Локальная папка
settings-microphone = Микрофон
settings-pointer-highlights = Собирать данные для подсветки указателя и нажатий
settings-quality = Качество
settings-refresh-browsers = Обновить список браузеров
settings-refresh-devices = Обновить устройства
settings-save-delivery = Сохранить выбор назначения
settings-save-location = Папка сохранения
settings-screenshot-cursor = Показывать указатель на скриншотах
settings-screenshots = Скриншоты
settings-setup-description = Выберите локальную папку перед первым захватом. Результаты также можно отправлять в доверенный браузер.
settings-setup-note = Локальная папка сохраняет доступ к результатам, когда браузер закрыт.
settings-setup-title = Выберите папку сохранения
settings-shortcuts = Сочетания клавиш
settings-shortcuts-description = Выберите поле и нажмите сочетание клавиш. Для отмены нажмите Esc.
settings-system-theme = Как в системе
settings-theme = Тема
settings-use-extension = Режим расширения
settings-video = Видео
settings-video-bitrate = Битрейт видео
settings-video-cursor = Показывать указатель в видео
settings-video-description = Выберите качество и максимальную длительность новых записей.
shortcut-capturing = Нажмите сочетание…
shortcut-not-set = Не задано
shortcut-pause-resume = Пауза или продолжение записи
shortcut-record-region = Запись области
shortcut-record-screen = Запись экрана
shortcut-record-window = Запись активного окна
shortcut-region = Снимок области
shortcut-screen = Снимок экрана
shortcut-stop = Остановка записи
shortcut-window = Снимок активного окна
value-fps = { $value } кадр/с
value-hours = { $count ->
    [one] { $count } час
    [few] { $count } часа
   *[many] { $count } часов
    }
value-kbps = { $value } кбит/с
value-mbps = { $value } Мбит/с
value-minutes = { $count ->
    [one] { $count } минута
    [few] { $count } минуты
   *[many] { $count } минут
    }
value-seconds = { $count ->
    [one] { $count } секунда
    [few] { $count } секунды
   *[many] { $count } секунд
    }

settings-choose-folder = Выбрать папку

shortcut-needs-modifier = Добавьте модификатор

settings-title = Sniptale — Настройки

panel-title = Захват Sniptale
panel-needs-destination = Перед захватом выберите папку сохранения в настройках.
panel-setup = Настроить захват

# $state is localized recording status. $time is active recording time in mm:ss.
panel-recording-time = { $state } · { $time }

panel-no-window = Сначала активируйте нужное окно, затем снова откройте эту панель.

# Общие сообщения web-интерфейса для песочницы и Tauri.
web-theme = Оформление
web-system = Системная
web-language = Язык
web-capture-toolbar = Панель захвата
web-capture-kind = Тип захвата
web-move-panel = Переместить панель захвата
web-hide-panel = Скрыть панель захвата
web-hide-panel-recording = Скрыть панель и продолжить запись
web-hide-panel-paused = Скрыть панель, оставив запись на паузе
web-not-supported = Этот backend не поддерживает захват. Захват не запустится
web-mode-unsupported = Этот режим захвата недоступен. Выберите другой режим
web-source-unsupported = Этот режим не поддерживает выбранный источник. Выберите другой источник
web-connection-failed = Нет связи с агентом. Откройте панель заново для подключения
web-phase-selecting = Выберите область…
web-phase-selecting-window = Выберите окно…
web-phase-starting = Запуск…
web-phase-saving = Сохранение…
web-paused = Пауза
web-outcome-saved = Файл сохранён в папку
web-outcome-discarded = Запись удалена
web-outcome-permission-denied = Нет разрешения на захват. Разрешите запись экрана в системных настройках и повторите попытку
web-outcome-save-failed = Не удалось сохранить в папку. Проверьте свободное место и откройте результаты захвата.
web-discard-title = Удалить эту запись?
web-discard-body = Эта запись не будет сохранена. Вместо удаления можно продолжить запись.
web-design-system = Дизайн-система
web-sandbox = Песочница компонентов
web-sandbox-note = Тестовый backend. Захват экрана и запись файлов не выполняются.
web-toolbar-title = Панель захвата
web-toolbar-description = Выберите тип и источник. Запустите захват с одной плавающей панели.
web-scenario = Сценарий
web-scenario-success = Успешный захват
web-scenario-permission-denied = Нет разрешения
web-scenario-save-failed = Ошибка сохранения
web-scenario-unsupported = Захват не поддерживается
web-reset = Сбросить пример
web-open-panel = Показать панель
web-preview = Предпросмотр
web-preview-description = Приложение использует эту панель и её компоненты.
web-contract-title = Один интерфейс, два клиента.
web-contract-description = Этот пример использует управляемые фикстуры. Приложение — типизированный клиент Tauri. Захватом, записью и файлами управляет Rust.
web-desktop-required = Откройте интерфейс в приложении или перейдите на /sandbox для просмотра тестовых компонентов.

web-text-preview = Проверка текста
web-text-normal = Обычный текст
web-text-expanded = Удлинённый текст
web-text-rtl = Справа налево (тест)
web-text-expanded-rtl = Длинный текст справа налево (тест)
web-text-scale = Масштаб панели

web-scenario-pending = Захват выполняется

web-capture-options = Параметры захвата
web-source-screen = Экран
web-source-window = Окно
web-window-system = При запуске захвата выберите окно в системном диалоге.
web-window-clear = Сбросить выбор окон
web-window-clear-required = Сбросьте прежний выбор окон в параметрах захвата
web-record-window = Окно для записи
web-window-choose = Выбрать окно
web-window-read-failed = Не удалось загрузить список окон. Обновите его.
web-window-refresh = Обновить список окон
web-window-checking = Поиск окна…
web-window-missing = Окно недоступно
web-window-empty = Нет доступных окон. Откройте нужное окно и обновите список.
web-command-window-lost = Окно для записи недоступно.
web-camera = Камера
web-camera-options = Выбрать камеру
web-camera-refresh = Обновить список камер
web-camera-loading = Поиск…
web-camera-device-missing = Камера недоступна
web-camera-missing = Камера не найдена. Подключите устройство и обновите список.
web-camera-mode = Режим
web-camera-auto = Автоматически
web-camera-fps = кадр/с
web-camera-check = Режимы
web-camera-check-hint = Для проверки режимов камера ненадолго включится.
web-camera-preview = Показывать превью
web-camera-hint = Камера сохраняется отдельным файлом в папке записи. Превью в запись экрана не попадёт.
web-command-camera-unavailable = Камера недоступна. Проверьте подключение и доступ к ней или выключите её на панели.
web-command-preview-unavailable = Не удалось скрыть превью от захвата. Отключите превью и повторите запись.
web-window-members = Окна записи
web-window-primary = Основное
web-window-add = Добавить окно
web-window-remove = Убрать окно
web-set-limit = Можно записывать до четырёх источников вместе с основным.
web-set-choice-failed = Не удалось изменить выбор. Обновите список и проверьте состояние записи.
web-set-imported = Видео сохранены в библиотеке
web-set-history = Передаём историю действий
web-set-stop-history = Остановить передачу истории
web-set-partial = Доступные файлы сохранены
web-set-unavailable = Часть данных недоступна
web-set-ready = Запись сохранена в папку
web-set-display = Экран или область
web-set-windows = Окна — { $count }
web-set-cameras = Камеры — { $count }
web-set-send = Отправить все в библиотеку
web-set-keep = Оставить в папке
web-set-withdraw = Отозвать отправку
web-set-waiting = Ждём подтверждения от совместимого расширения
web-set-declined = Расширение не приняло запись
web-set-not-ready = Запись неполная или время дорожек не удалось сверить. Файлы останутся в папке.
web-set-folder = Каждый источник сохранится отдельным файлом в папке записи.
web-set-saved = Сохранено файлов в папку — { $saved }
web-set-interrupted = Запись части источников прервалась. Сохранено файлов — { $saved } из { $total }.
web-outcome-partial = Сохранено файлов — { $saved } из { $total }. Проверьте папку и повторите обработку в меню значка Sniptale.
web-outcome-set-failed = Проверьте папку и свободное место. Повторите обработку в меню значка Sniptale.
web-frame-size = Размер кадра окна
web-frame-current = Как есть
web-frame-maximize = Развернуть
web-frame-custom = Свой размер кадра
web-frame-width = Ширина в пикселях
web-frame-height = Высота в пикселях
web-frame-apply = Применить размер
web-frame-cancel = Отменить ввод
web-frame-even = Укажите чётные размеры от 2 × 2 до 7680 × 4320.
web-frame-restore = Только на время записи
web-recording-quality = Качество видео
web-app-settings = Настройки приложения
web-app-settings-description = Оформление и язык всего приложения
web-preferences-failed = Не удалось сохранить настройки. Повторите попытку

web-outcome-capture-failed = Не удалось выполнить захват. Попробуйте снова
web-outcome-cancelled = Захват отменён

web-general = Общие
web-general-description = Оформление и язык меняются сразу
web-settings-sections = Разделы настроек
web-bitrate-automatic = Оставьте поле пустым для автоматической настройки качества
web-seconds-short = сек
web-pointer-highlights-detail = Дополнительные данные о движении указателя и кликах
web-settings-unavailable = Настройки недоступны · изменения сохранены в форме
web-settings-saving = Применяем изменения…
web-settings-unsaved = Есть неприменённые изменения
web-settings-up-to-date = Нет несохранённых изменений
web-settings-preview = Пример настроек · тестовые данные
web-preview-microphone = Тестовый микрофон
web-settings-scenario-ready = Готово
web-settings-scenario-save-failed = Ошибка сохранения
web-settings-scenario-pending = Применение
web-settings-scenario-unavailable = Недоступно

web-settings-stale = Настройки изменились. Откройте их заново перед применением изменений
web-settings-invalid = Проверьте папку, числовые значения и сочетания клавиш и повторите попытку
web-settings-load-failed = Не удалось загрузить настройки
web-settings-loading = Загрузка настроек…
web-retry = Повторить

web-delivery-description = Выберите, как сохранять файлы и отправлять их в расширение.
web-delivery-empty = Подключите расширение Sniptale, чтобы добавить браузер
web-delivery-missing = Получатель больше недоступен
web-preview-browser = Тестовый браузер — Личный

web-setup-required = Выберите папку для сохранения. Она нужна и для отправки в браузер.
web-command-busy = Другое действие захвата ещё выполняется. Дождитесь завершения и повторите попытку
web-command-rejected = Состояние захвата изменилось. Проверьте доступные действия и повторите попытку
web-command-unavailable = Действие захвата недоступно. Повторите попытку
web-capture-unavailable = Захват временно недоступен
web-scenario-setup-required = Требуется папка сохранения
web-scenario-command-refused = Команда отклонена
web-scenario-connection-failed = Ошибка соединения

web-window-action-failed = Действие окна недоступно

web-window-unavailable = Активируйте нужное окно и вернитесь к панели
web-command-microphone-unavailable = Микрофон недоступен. Выберите другой вход или выключите микрофон на панели.
web-no-microphones = Нет доступных микрофонов. Подключите или включите микрофон и обновите список.
web-command-source-unavailable = Нет доступного окна захвата. Активируйте нужное окно и повторите попытку
web-scenario-window-lost = Окно стало недоступно
web-scenario-camera-lost = Камера стала недоступна

native-settings-title = Настройки Sniptale
native-capture-title = Захват Sniptale

web-dialog-connection-title = Разрешить подключение браузера?
web-dialog-connection-body = Расширение сможет подключаться к этой сборке Sniptale через указанную программу без повторного запроса.
web-dialog-extension = Расширение
web-dialog-launcher = Программа запуска
web-dialog-launcher-diagnostic = Название программы не подтверждает подлинность браузера.
web-dialog-allow = Разрешить
web-dialog-deny = Отклонить
web-dialog-destination-title = Файл сохранён в папку
web-dialog-destination-body = Чтобы добавить копию в библиотеку, выберите браузер.
web-dialog-destination-retained = Файл можно восстановить. Отправьте его в браузер или оставьте на потом.
web-dialog-local-folder = Оставить только в папке
web-dialog-later = Оставить на потом
web-dialog-export-profile = Профиль браузера
web-dialog-export-job-title = Экспортировать видео в фоне?
web-dialog-export-job-body = Приложение получит одно видео на 12 секунд и настройки фона, затем создаст MP4 на этом компьютере, даже если закрыть браузер. Профиль сможет забрать результат в течение 7 дней.
web-dialog-export-job-action = Разрешить один раз
web-dialog-restore-export-title = Возобновить экспорт?
web-dialog-restore-export-body = Разрешить этому профилю продолжить передачу или получить готовое видео. Для другого проекта потребуется новое разрешение.
web-dialog-restore-export-action = Возобновить
web-dialog-discard-export-title = Удалить готовое видео?
web-dialog-discard-export-body = Браузер ещё не подтвердил сохранение. На этом компьютере может остаться единственная копия видео. Удаление нельзя отменить.
web-dialog-discard-export-action = Удалить видео
web-dialog-quit-recording-title = Остановить запись и выйти?
web-dialog-quit-recording-body = Перед выходом Sniptale остановит запись и сохранит видео.
web-dialog-stop-exit = Сохранить и выйти
web-dialog-saved-no-browser = Нет подключённых браузеров. Можно оставить файл в папке или выбрать браузер позже.
web-dialog-retained-no-browser = Файл доступен для восстановления. Подключите браузер или выберите папку в настройках.
web-dialog-unsaved-title = Сбросить изменения?
web-dialog-expired = Запрос недоступен
web-dialog-unavailable = Закройте это окно и повторите действие.
web-capture-mode = Режим захвата
web-video-encoding = Кодирование
web-profile-scope = Профиль захвата
web-delivery-scope = Передача результатов
web-settings-revert = Отменить правки

web-result-title = Результаты захвата
web-result-previous = Предыдущий снимок
web-result-next = Следующий снимок
web-result-count = { $current } из { $total }
web-result-expand = Увеличить превью
web-result-compact = Свернуть превью
web-result-image = Превью снимка
web-result-no-preview = Превью недоступно
web-result-loading = Загрузка…
web-result-copy = Копировать
web-result-editor = Открыть в редакторе
web-folder-failed = Файл сохранён. Не удалось открыть папку
web-result-send-all = Отправить все ({ $count })
web-setup-delivery = Настроить автоотправку
web-folder-auto = Сохранять в папку автоматически
web-library-auto = Отправлять в библиотеку автоматически
web-result-batch-failed = Не все снимки отправлены. Проверьте оставшиеся.
web-result-library = В библиотеку
web-result-save = Сохранить PNG
web-result-copied = Изображение скопировано
web-result-saved = PNG сохранён
web-result-waiting = Снимок назначен профилю браузера. Ожидается подтверждение.
web-result-empty = Нет ожидающих снимков.
web-result-failure = Не удалось выполнить действие. Обновите результат или повторите попытку.
web-result-browser-missing = Профиль браузера недоступен
web-result-working = Выполняется…
web-result-idle = Здесь появятся новые снимки, если включён выбор действия после захвата.
web-result-rejected = Браузер не принял снимок. Повторите отправку в выбранный профиль.

web-result-choose-profile = Выберите профиль
web-result-connect = Подключите расширение для работы с библиотекой.
web-result-copy-failed = Не удалось скопировать снимок. Повторите копирование.
web-result-save-failed = Проверьте папку и свободное место, затем повторите сохранение.
web-result-send-failed = Не удалось подтвердить передачу. Проверьте профиль браузера.
web-result-read-failed = Не удалось обновить результаты.
web-result-save-retained = Повторите сохранение PNG в исходную папку.
web-result-saving = Сохраняем PNG…
web-result-retain = После копирования снимок останется здесь.
web-result-and-edit = Сохранить в библиотеку и запросить открытие редактора
web-result-updated = Список результатов изменился.
web-result-remaining = Снимки в ожидании
web-result-more = Есть ещё снимки в ожидании.
web-result-finished = Больше нет ожидающих снимков.
web-result-close = Закрыть
web-after-capture = После захвата
web-delivery-auto-folder = Сохранять снимки и видео в локальную папку.
web-delivery-auto-browser = Сначала пробовать сохранить файл в папку, затем отправлять его в библиотеку выбранного браузера.
web-delivery-ask-screenshot = Можно скопировать снимок, сохранить его, отправить или оставить на потом.
web-delivery-ask-recording = Сначала пробовать сохранить видео в папку. Потом предложить отправку в браузер.
web-delivery-reselect = Браузер недоступен. Выберите другой профиль или локальную папку.
web-delivery-open-folder-settings = Перейти к выбору папки
web-settings-advanced = Дополнительно
web-settings-shortcut-conflict = Это сочетание уже назначено другому действию. Выберите другое.
web-settings-fix-shortcuts = Устраните повторы на странице «Сочетания клавиш».
web-settings-shortcut-invalid = Нажмите Ctrl, Alt, Shift или Win вместе с буквой, цифрой или функциональной клавишей. Также можно выбрать Print Screen.

# Меню и уведомления в трее
web-retained-title = Не удалось сохранить в папку
tray-open-panel = Показать панель захвата
tray-retry-pending = Повторить обработку ожидающих результатов
tray-open-folder = Открыть папку сохранения
tray-quit = Выйти из Sniptale
tray-current-video = Записать текущий экран
tray-window-video = Записать активное окно
tray-region-video = Записать область…
tray-idle = Готово к захвату
tray-preparing = Подготовка записи
tray-recording = Идёт запись
tray-paused = Запись приостановлена
tray-saving = Сохранение записи
tray-tooltip = Sniptale · { $status }
tray-need-folder = Перед началом выберите локальную папку в настройках захвата.
tray-saved = Файл сохранён в выбранную папку.
tray-waiting = Ждём выбранный браузер. Откройте результаты захвата, чтобы увидеть ожидающие материалы.
tray-save-failed = Не удалось сохранить в папку. Проверьте доступ и свободное место, затем повторите обработку ожидающих результатов.
tray-action-failed = Сейчас это действие недоступно. Проверьте состояние в Sniptale.
tray-connect = Для этого действия подключите расширение браузера.

# Восстановление только незавершённых локальных захватов.
web-recovery-title = Ожидающие результаты
web-recovery-review = К снимкам
web-recovery-refresh = Обновить
web-recovery-empty = Нет ожидающих файлов и передач.
web-recovery-more = В списке показаны не все результаты.
web-recovery-partial = Часть результатов не удалось загрузить.
web-recovery-saved = В папке
web-recovery-unsaved = Файл не подтверждён
web-recovery-waiting = Ждём браузер
web-recovery-rejected = Браузер отклонил
web-recovery-accepted = Запрос принят
web-recovery-check = Обновите список для проверки.
web-recovery-refused = Не удалось начать восстановление. Обновите список и повторите попытку.
web-recovery-retry = Повторить для этого результата
web-recovery-disabled = Повтор недоступен
web-capture-pending-results = Ожидают решения
web-capture-setup-on = Вкл.
web-capture-setup-off = Выкл.
web-capture-setup-cursor = Показывать курсор
web-capture-setup-events = Сбор данных курсора и кликов
web-capture-setup-ask-video = Сохранить в папку, затем спросить об отправке.
web-capture-setup-ask-screenshot = Спросить, что сделать со снимком.
web-capture-setup-auto-browser = Локальная папка, затем библиотека
web-capture-setup-recipient = Для отправки нужен профиль браузера.

web-session-title = Дополнительные настройки
web-quality-balanced = Баланс
web-quality-ultra = Макс.
web-session-hint = Изменения действуют до перезапуска Sniptale.
web-session-edited = Изменено
web-session-reset = Сбросить
web-session-local = Только в папку
web-session-ask = Спросить
web-session-browser = В библиотеку
web-session-invalid-duration = Укажите длительность от 1 до 43 200 секунд.
web-input-microphone = Выбор микрофона
web-input-system = Параметры системного звука
web-capture-level = Громкость записи
web-device-loading = Поиск устройств…
web-system-output = Звук с основного выхода Windows
web-record-short = Запись
