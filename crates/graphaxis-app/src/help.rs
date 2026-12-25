//! Ayuda de cada algoritmo y métrica en lenguaje llano.

use crate::{
    icons::Icon,
    names,
    theme::{self, Tokens},
    widgets::{heading, Btn},
};
use egui::{Align, Layout, Popup, PopupCloseBehavior, RichText, ScrollArea, Ui};
use graphaxis_algo::similarity::Metric;
use graphaxis_core::view::{column, metric, Lang, LayoutKind};
use graphaxis_mcp::jobs::Job;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Topic {
    Degree,
    Strength,
    PageRank,
    Hits,
    Betweenness,
    Harmonic,
    Eigenvector,
    Katz,
    KCore,
    Clustering,
    Components,
    Topological,
    CriticalPath,
    MinTree,
    MaxTree,
    Communities,
    Path,
    MaxFlow,
    MinCost,
    Distance,
    Places,
    Cycles,
    PassThrough,
    Brokers,
    Participation,
    Outliers,
    Critical,
    Removal,
    Regional,
    Percolation,
    Links,
    CommonNeighbors,
    Jaccard,
    AdamicAdar,
    ResourceAllocation,
    Cosine,
    Preferential,
    Evaluation,
    Similar,
    Duplicates,
    ForceAtlas,
    Fruchterman,
    Circular,
    Radial,
    Hierarchical,
}

/// Qué calcula, cuándo usarlo, cómo leerlo y sus límites.
type Text = [&'static str; 4];

impl Topic {
    #[cfg(test)]
    pub const ALL: [Self; 45] = {
        use Topic::*;
        [
            Degree,
            Strength,
            PageRank,
            Hits,
            Betweenness,
            Harmonic,
            Eigenvector,
            Katz,
            KCore,
            Clustering,
            Components,
            Topological,
            CriticalPath,
            MinTree,
            MaxTree,
            Communities,
            Path,
            MaxFlow,
            MinCost,
            Distance,
            Places,
            Cycles,
            PassThrough,
            Brokers,
            Participation,
            Outliers,
            Critical,
            Removal,
            Regional,
            Percolation,
            Links,
            CommonNeighbors,
            Jaccard,
            AdamicAdar,
            ResourceAllocation,
            Cosine,
            Preferential,
            Evaluation,
            Similar,
            Duplicates,
            ForceAtlas,
            Fruchterman,
            Circular,
            Radial,
            Hierarchical,
        ]
    };

    pub fn of_job(j: &Job) -> Self {
        match j {
            Job::Degree => Self::Degree,
            Job::PageRank { .. } => Self::PageRank,
            Job::Hits => Self::Hits,
            Job::Betweenness { .. } => Self::Betweenness,
            Job::Harmonic { .. } => Self::Harmonic,
            Job::Eigenvector => Self::Eigenvector,
            Job::Katz { .. } => Self::Katz,
            Job::KCore => Self::KCore,
            Job::Clustering => Self::Clustering,
            Job::Components => Self::Components,
            Job::Topological => Self::Topological,
            Job::CriticalPath => Self::CriticalPath,
            Job::Forest { maximum: false } => Self::MinTree,
            Job::Forest { maximum: true } => Self::MaxTree,
            Job::Communities { .. } => Self::Communities,
            Job::Path { .. } => Self::Path,
            Job::MaxFlow => Self::MaxFlow,
            Job::MinCost { .. } => Self::MinCost,
            Job::Regional { .. } => Self::Regional,
            Job::Cycles(_) => Self::Cycles,
            Job::PassThrough(_) => Self::PassThrough,
            Job::Brokers(_) => Self::Brokers,
            Job::Outliers { .. } => Self::Outliers,
            Job::Critical => Self::Critical,
            Job::Impact => Self::Removal,
            Job::Percolation(_) => Self::Percolation,
            Job::Links { .. } => Self::Links,
            Job::Evaluate { .. } => Self::Evaluation,
            Job::Duplicates(_) => Self::Duplicates,
        }
    }

    pub fn of_similarity(m: Metric) -> Self {
        match m {
            Metric::CommonNeighbors => Self::CommonNeighbors,
            Metric::Jaccard => Self::Jaccard,
            Metric::AdamicAdar => Self::AdamicAdar,
            Metric::ResourceAllocation => Self::ResourceAllocation,
            Metric::Cosine => Self::Cosine,
            Metric::PreferentialAttachment => Self::Preferential,
        }
    }

    pub fn of_layout(k: LayoutKind) -> Self {
        match k {
            LayoutKind::ForceAtlas2 => Self::ForceAtlas,
            LayoutKind::FruchtermanReingold => Self::Fruchterman,
            LayoutKind::Circular => Self::Circular,
            LayoutKind::Radial => Self::Radial,
            LayoutKind::Hierarchical => Self::Hierarchical,
        }
    }

    /// Ayuda de una columna calculada.
    pub fn of_column(name: &str) -> Option<Self> {
        Some(match name {
            metric::DEGREE | metric::IN_DEGREE | metric::OUT_DEGREE => Self::Degree,
            metric::STRENGTH | metric::IN_STRENGTH | metric::OUT_STRENGTH => Self::Strength,
            metric::PAGERANK => Self::PageRank,
            metric::HUB | metric::AUTHORITY => Self::Hits,
            metric::BETWEENNESS => Self::Betweenness,
            metric::HARMONIC => Self::Harmonic,
            metric::KCORE => Self::KCore,
            metric::CLUSTERING | metric::TRIANGLES => Self::Clustering,
            metric::COMMUNITY => Self::Communities,
            metric::WCC | metric::SCC => Self::Components,
            metric::ARTICULATION | metric::BRIDGE => Self::Critical,
            metric::PARTICIPATION => Self::Participation,
            metric::PASS_THROUGH => Self::PassThrough,
            metric::OUTLIER => Self::Outliers,
            metric::FLOW | metric::MIN_CUT => Self::MaxFlow,
            metric::SATURATED => Self::MinCost,
            metric::EIGENVECTOR => Self::Eigenvector,
            metric::KATZ => Self::Katz,
            metric::TOPO_ORDER => Self::Topological,
            metric::CRITICAL => Self::CriticalPath,
            metric::FOREST => Self::MinTree,
            metric::FOREST_MAX => Self::MaxTree,
            column::DISTANCE => Self::Distance,
            _ => return None,
        })
    }

    pub fn title(self, l: Lang) -> &'static str {
        use Topic::*;
        match self {
            Degree => l.t("Grado", "Degree"),
            Strength => l.t("Fuerza", "Strength"),
            PageRank => "PageRank",
            Hits => l.t("HITS: hubs y autoridades", "HITS: hubs and authorities"),
            Betweenness => l.t("Intermediación", "Betweenness"),
            Harmonic => l.t("Cercanía armónica", "Harmonic closeness"),
            Eigenvector => l.t("Autovector", "Eigenvector"),
            Katz => "Katz",
            KCore => "K-Core",
            Clustering => l.t("Agrupamiento y triángulos", "Clustering and triangles"),
            Components => l.t("Componentes conexos", "Connected components"),
            Topological => l.t("Orden topológico", "Topological order"),
            CriticalPath => l.t("Ruta crítica", "Critical path"),
            MinTree => l.t("Árbol de expansión mínimo", "Minimum spanning tree"),
            MaxTree => l.t("Árbol de expansión máximo", "Maximum spanning tree"),
            Communities => l.t("Comunidades", "Communities"),
            Path => l.t("Camino más corto", "Shortest path"),
            MaxFlow => l.t("Flujo máximo y corte", "Maximum flow and cut"),
            MinCost => l.t("Flujo de coste mínimo", "Minimum-cost flow"),
            Distance => l.t("Distancia en km", "Distance in km"),
            Places => l.t("Búsqueda de coordenadas", "Finding coordinates"),
            Cycles => l.t("Ciclos sospechosos", "Suspicious cycles"),
            PassThrough => l.t("Nodos de paso", "Pass-through nodes"),
            Brokers => l.t("Intermediarios", "Brokers"),
            Participation => l.t("Participación", "Participation"),
            Outliers => l.t("Valores atípicos", "Outliers"),
            Critical => l.t("Articulaciones y puentes", "Cut vertices and bridges"),
            Removal => l.t("Simulación de caídas", "Removal simulation"),
            Regional => l.t("Escenario geográfico", "Geographic scenario"),
            Percolation => l.t("Curva de percolación", "Percolation curve"),
            Links => l.t("Enlaces probables", "Likely links"),
            CommonNeighbors => l.t("Vecinos comunes", "Common neighbours"),
            Jaccard => "Jaccard",
            AdamicAdar => "Adamic-Adar",
            ResourceAllocation => l.t("Asignación de recursos", "Resource allocation"),
            Cosine => l.t("Coseno", "Cosine"),
            Preferential => l.t("Conexión preferencial", "Preferential attachment"),
            Evaluation => l.t("Evaluación de medidas", "Measure evaluation"),
            Similar => l.t("Nodos parecidos", "Similar nodes"),
            Duplicates => l.t("Posibles duplicados", "Possible duplicates"),
            ForceAtlas => names::layout(LayoutKind::ForceAtlas2, l),
            Fruchterman => names::layout(LayoutKind::FruchtermanReingold, l),
            Circular => names::layout(LayoutKind::Circular, l),
            Radial => names::layout(LayoutKind::Radial, l),
            Hierarchical => names::layout(LayoutKind::Hierarchical, l),
        }
    }

    pub fn text(self, l: Lang) -> Text {
        match l {
            Lang::Es => self.es(),
            Lang::En => self.en(),
        }
    }

    fn es(self) -> Text {
        use Topic::*;
        match self {
            Degree => [
                "Cuenta las conexiones de cada nodo. Si las aristas tienen sentido, separa las que entran y las que salen.",
                "Como primera mirada: quién tiene más relaciones.",
                "Más alto, más conexiones. Dos aristas entre los mismos nodos cuentan dos veces.",
                "No distingue relaciones importantes de triviales ni mira más allá de los vecinos directos.",
            ],
            Strength => [
                "Suma los pesos de las conexiones de cada nodo: importe movido, unidades enviadas o lo que represente el peso.",
                "Cuando importa el volumen y no solo el número de relaciones.",
                "Está en las mismas unidades que el peso. Una fuerza alta con pocas conexiones indica relaciones muy grandes.",
                "Una sola arista enorme puede dominar el resultado. Sin columna de peso equivale al grado.",
            ],
            PageRank => [
                "Reparte importancia por la red: un nodo es importante si recibe enlaces de otros que también lo son.",
                "Para encontrar nodos influyentes en redes con sentido: citas, pagos, dependencias.",
                "Todos los valores suman 1. Compara unos con otros; el número aislado dice poco.",
                "Mide posición en la red, no culpabilidad ni calidad. La amortiguación cambia algo el orden.",
            ],
            Hits => [
                "Da dos notas: autoridad, para quien recibe enlaces de buenos hubs, y hub, para quien apunta a buenas autoridades.",
                "Cuando hay dos papeles distintos, como quien distribuye y quien concentra.",
                "Un nodo puede ser alto en una nota y bajo en la otra. Cada una suma 1.",
                "Tiende a fijarse en la zona más densa y a ignorar el resto. Sin sentido en las aristas, ambas notas coinciden.",
            ],
            Betweenness => [
                "Mide cuántos caminos más cortos entre otros nodos pasan por cada uno.",
                "Para localizar intermediarios y cuellos de botella.",
                "Más alto, más dependen los demás de él para llegar unos a otros. Puede ser alto con pocas conexiones.",
                "Cuenta saltos, no pesos. Con más de 5.000 nodos se estima con una muestra, ajustable en Parámetros.",
            ],
            Harmonic => [
                "Mide lo cerca que está cada nodo del resto, sumando el inverso de las distancias.",
                "Para saber desde dónde se alcanza antes toda la red.",
                "Más alto, más cerca de los demás. Funciona aunque la red esté partida.",
                "Cuenta saltos, no pesos. Con más de 5.000 nodos se estima con una muestra.",
            ],
            Eigenvector => [
                "Un nodo puntúa alto si sus vecinos también puntúan alto.",
                "Para ver quién está bien relacionado, no solo muy relacionado.",
                "Solo sirve para comparar nodos entre sí. Si aparece ≈, el cálculo no terminó de estabilizarse.",
                "En redes con sentido y sin ciclos casi todo queda en cero: usa Katz o PageRank.",
            ],
            Katz => [
                "Cuenta todos los recorridos que llegan a un nodo y da menos valor a los más largos.",
                "Como el autovector, pero en redes jerárquicas o sin ciclos.",
                "Compara nodos entre sí. Un α pequeño mira solo cerca; uno grande, más lejos.",
                "Si α es demasiado grande no converge y aparece ≈. En automático se elige un valor seguro.",
            ],
            KCore => [
                "Pela la red por capas, quitando primero los nodos menos conectados. El número es la última capa en la que aguanta cada uno.",
                "Para encontrar el núcleo más compacto.",
                "Un nodo de núcleo 5 tiene al menos 5 vecinos que también son de núcleo 5 o más.",
                "Muchos nodos comparten valor, así que no sirve para ordenar con detalle. Ignora sentido y pesos.",
            ],
            Clustering => [
                "Mira si los vecinos de un nodo están conectados entre sí y cuenta los triángulos que forman.",
                "Para distinguir grupos cerrados de nodos que unen mundos separados.",
                "Va de 0 a 1: con 1, todos sus vecinos se conocen; con 0, ninguno.",
                "Con pocos vecinos salta fácilmente a 0 o a 1. Ignora sentido y pesos.",
            ],
            Components => [
                "Separa la red en trozos sin conexión entre sí. El fuerte exige además poder ir y volver siguiendo el sentido.",
                "Para saber si la red es una sola pieza y qué ha quedado aislado.",
                "Los nodos con el mismo número están en el mismo trozo.",
                "Una única arista basta para unir dos trozos: no mide lo sólida que es la unión.",
            ],
            Topological => [
                "Ordena los nodos para que todas las aristas vayan hacia delante.",
                "Para planificar tareas, compilaciones o dependencias.",
                "El 1 va primero. Todo lo que necesita un nodo tiene un número menor.",
                "Solo existe si no hay ciclos; si los hay, se muestran. Suele haber varios órdenes válidos y se da uno.",
            ],
            CriticalPath => [
                "Busca la cadena de aristas encadenadas con mayor suma de pesos.",
                "En proyectos: si el peso es duración, es la secuencia que fija el plazo total.",
                "Un retraso en cualquier punto de esa ruta retrasa el final.",
                "No admite ciclos. Usa el peso de las aristas, no los datos de los nodos.",
            ],
            MinTree => [
                "Elige las aristas justas para mantener todo unido con la menor suma de pesos.",
                "Para diseñar una red barata o ver el esqueleto de una muy densa.",
                "Las aristas marcadas forman el árbol; las demás son redundantes para la conexión.",
                "Ignora el sentido. Al no dejar alternativas, si falla una arista la red se parte.",
            ],
            MaxTree => [
                "Elige las aristas justas para mantener todo unido con la mayor suma de pesos.",
                "Cuando el peso es intensidad y quieres quedarte con las relaciones más fuertes.",
                "Las aristas marcadas son el esqueleto más fuerte de la red.",
                "Ignora el sentido y puede dejar fuera aristas fuertes si no hacen falta para unir.",
            ],
            Communities => [
                "Agrupa los nodos que se conectan más entre ellos que con el resto.",
                "Para descubrir grupos que no están escritos en los datos.",
                "Q mide lo nítida que es la división: por encima de 0,3 suele haber grupos claros. Más resolución γ, grupos más pequeños.",
                "Siempre encuentra algún grupo, incluso en redes sin ellos. El número de cada grupo no significa nada.",
            ],
            Path => [
                "Busca la ruta entre dos nodos con menor suma de coste, tiempo, distancia o peso, y también las siguientes mejores.",
                "Para saber cómo se conectan dos nodos y qué alternativas hay.",
                "El total está en las unidades de la columna elegida. Las alternativas van de mejor a peor.",
                "No tiene en cuenta la capacidad. No admite valores negativos y respeta el sentido de las aristas.",
            ],
            MaxFlow => [
                "Calcula cuánto puede llegar como mucho desde los orígenes a los destinos sin superar la capacidad de ninguna arista.",
                "Para saber el límite de una red y qué lo provoca.",
                "El corte mínimo son las aristas que limitan el total: ampliar otras no sirve de nada.",
                "No mira el coste. Suele haber varios repartos con el mismo total y se muestra uno.",
            ],
            MinCost => [
                "Reparte el máximo envío posible entre orígenes y destinos gastando lo menos posible.",
                "Para planificar un suministro con costes y capacidades distintos por ruta.",
                "El coste total es la suma de unidades por coste. Una arista saturada va al límite: es candidata a ampliarse.",
                "El coste por unidad es fijo: no contempla descuentos, costes fijos ni tiempos de espera.",
            ],
            Distance => [
                "Longitud en línea recta sobre la superficie de la Tierra entre los dos extremos de la arista.",
                "Como coste aproximado cuando no tienes la distancia real por carretera, mar o aire.",
                "Está en kilómetros. Queda vacía si falta la ubicación de algún extremo.",
                "La ruta real siempre es más larga. Si solo se conoce el país, se mide desde un punto que lo representa.",
            ],
            Places => [
                "Busca la ciudad y el país de cada nodo en una tabla incluida en la aplicación.",
                "Cuando los datos dicen dónde está algo pero no traen latitud y longitud.",
                "La precisión indica si el punto es exacto, el centro de la ciudad o solo el país.",
                "No adivina: si hay varios lugares con ese nombre o no lo encuentra, lo deja en una lista. No incluye calles ni pueblos pequeños.",
            ],
            Cycles => [
                "Busca recorridos que salen de un nodo y vuelven a él siguiendo el sentido de las aristas.",
                "Para detectar facturación circular, participaciones cruzadas o dependencias circulares.",
                "El volumen suma todo el ciclo; el cuello es su arista menor, lo que de verdad pudo dar la vuelta entera.",
                "Un ciclo no prueba un fraude: muchos son actividad normal. No comprueba que las fechas vayan en orden.",
            ],
            PassThrough => [
                "Busca nodos con muchas entradas y salidas en los que casi todo lo que entra vuelve a salir.",
                "Para detectar cuentas puente, como las que fraccionan dinero.",
                "La retención es la parte que se queda: 0 significa que sale todo lo que entró.",
                "Un distribuidor o una pasarela de pago legítimos se comportan igual. Hay que revisar el contexto.",
            ],
            Brokers => [
                "Busca nodos por los que pasan muchos caminos y que además se relacionan con varias comunidades.",
                "Para localizar a quien conecta grupos que apenas se tratan entre sí.",
                "Se ordenan por intermediación multiplicada por participación.",
                "Depende de las comunidades detectadas: con otra resolución pueden cambiar.",
            ],
            Participation => [
                "Mide lo repartidas que están las conexiones de un nodo entre comunidades.",
                "Para distinguir nodos internos de nodos que conectan grupos.",
                "0 significa que todo queda en un grupo; cerca de 1, que se reparte entre muchos.",
                "Con pocas conexiones varía mucho. Depende de las comunidades detectadas.",
            ],
            Outliers => [
                "Compara el grado, la fuerza y los pesos de cada elemento con lo habitual en su propia comunidad.",
                "Para encontrar importes o niveles de actividad que no encajan con su entorno.",
                "Z indica lo lejos que está de lo normal. A partir de 3,5 es llamativo; el signo dice si es por exceso o por defecto.",
                "Raro no es incorrecto. No se evalúan las comunidades con menos de 8 miembros.",
            ],
            Critical => [
                "Encuentra los nodos (articulaciones) y aristas (puentes) cuya pérdida parte la red.",
                "Para localizar puntos únicos de fallo.",
                "Van primero los que dejan aislados a más nodos.",
                "Solo mira fallos de uno en uno y si queda conexión, no si la capacidad restante basta.",
            ],
            Removal => [
                "Quita temporalmente nodos o aristas y compara la red antes y después.",
                "Para responder a «¿qué pasa si falla esto?» sin tocar los datos.",
                "Fíjate en cuántos nodos quedan separados del bloque principal y en el flujo que se pierde.",
                "Es una foto fija: no simula reacciones ni fallos en cadena.",
            ],
            Regional => [
                "Hace caer todos los nodos de un país o de un radio en kilómetros y repite el reparto de suministro.",
                "Para medir la dependencia de una zona ante un desastre, un cierre o una sanción.",
                "La demanda sin atender es lo que antes llegaba y ahora no. El coste puede bajar solo porque se entrega menos.",
                "Supone que la zona cae entera a la vez y que lo demás no cambia. Los nodos sin ubicación no caen.",
            ],
            Percolation => [
                "Retira nodos poco a poco, por importancia o al azar, y mide cuánto queda unido.",
                "Para comparar la resistencia a un ataque dirigido con la resistencia a fallos casuales.",
                "Si la curva cae pronto, la red es frágil. R resume la curva: de 0 a 0,5, cuanto mayor, más resistente.",
                "El orden de retirada se fija al principio y no se recalcula. Solo mide conexión, no capacidad.",
            ],
            Links => [
                "Busca pares sin conectar que, por los vecinos que comparten, se parecen a pares que sí lo están.",
                "Para descubrir relaciones que pueden faltar en los datos.",
                "Más puntuación, más indicios. Los vecinos en común explican cada sugerencia.",
                "Es una pista, no un hecho comprobado. Evalúa antes las medidas: en algunas redes ninguna acierta.",
            ],
            CommonNeighbors => [
                "Cuenta los vecinos que comparten dos nodos.",
                "Cuando buscas lo más fácil de explicar.",
                "Es un número entero: 5 significa cinco vecinos en común.",
                "Favorece a los nodos muy conectados, que comparten vecinos con casi todos.",
            ],
            Jaccard => [
                "Divide los vecinos en común entre todos los vecinos de los dos.",
                "Para comparar nodos de tamaños distintos sin premiar a los grandes.",
                "Va de 0 a 1: con 1 tienen exactamente los mismos vecinos.",
                "Con muy pocos vecinos da valores altos por casualidad.",
            ],
            AdamicAdar => [
                "Suma los vecinos en común dando más valor a los que tienen pocas conexiones.",
                "Buena opción inicial para casi cualquier red.",
                "Compartir un contacto poco habitual cuenta más que compartir uno que conoce a todos.",
                "No tiene máximo: solo sirve para ordenar, no como porcentaje.",
            ],
            ResourceAllocation => [
                "Como Adamic-Adar, pero resta mucho más valor a los vecinos muy conectados.",
                "En redes con unos pocos nodos enormes.",
                "Imagina que cada vecino en común reparte una unidad entre todos sus contactos: esto es lo que llega.",
                "No tiene máximo. Los contactos muy conectados casi dejan de contar.",
            ],
            Cosine => [
                "Divide los vecinos en común entre la media geométrica de los vecinos de cada uno.",
                "Parecido a Jaccard, más tolerante cuando uno tiene muchos más vecinos que el otro.",
                "Va de 0 a 1: con 1 tienen exactamente los mismos vecinos.",
                "Con muy pocos vecinos da valores altos por casualidad.",
            ],
            Preferential => [
                "Multiplica el número de conexiones de los dos nodos.",
                "En redes donde lo grande atrae a lo grande.",
                "Más alto cuanto más conectados están ambos, aunque no compartan nada.",
                "No mira vecinos en común, así que explica poco. Solo se prueban los nodos más conectados.",
            ],
            Evaluation => [
                "Oculta algunas aristas que sí existen, intenta recuperarlas con cada medida y cuenta los aciertos.",
                "Antes de fiarte de los enlaces probables.",
                "AUC de 0,5 es azar y 1 es perfecto. La precisión es la parte de las primeras sugerencias que eran aristas ocultas.",
                "Mide cómo recupera lo conocido, no garantiza lo desconocido. Si avisa de que ninguna supera al azar, no uses las sugerencias.",
            ],
            Similar => [
                "Ordena los nodos que más vecinos comparten con el elegido.",
                "Para encontrar equivalentes: proveedores alternativos, cuentas con el mismo patrón.",
                "La lista muestra los vecinos en común que explican cada parecido.",
                "Se basa en las conexiones, no en los demás datos. Parecidos no significa relacionados.",
            ],
            Duplicates => [
                "Busca nodos que podrían ser la misma entidad por el parecido del nombre y de sus vecinos.",
                "Al unir datos de varias fuentes o con nombres escritos a mano.",
                "La puntuación combina nombre y vecinos. Compara los dos nodos antes de decidir.",
                "Nunca fusiona solo. Empresas distintas pueden llamarse casi igual, y puede no ver nombres muy diferentes.",
            ],
            ForceAtlas => [
                "Coloca los nodos como si se repelieran y las aristas fueran muelles.",
                "La mejor opción general para redes medianas y grandes.",
                "Los grupos que se ven juntos suelen estar muy conectados.",
                "La posición exacta, el giro y la distancia entre grupos lejanos no significan nada.",
            ],
            Fruchterman => [
                "Coloca los nodos con fuerzas que buscan distancias parecidas entre vecinos.",
                "Para redes pequeñas que quieras ver repartidas de forma uniforme.",
                "Los nodos conectados quedan cerca.",
                "Separa peor los grupos que ForceAtlas2. La posición exacta no significa nada.",
            ],
            Circular => [
                "Coloca los nodos en círculo, juntando los de la misma comunidad.",
                "Para ver cuánta conexión hay dentro de los grupos y entre ellos.",
                "Las líneas que cruzan el centro unen grupos distintos.",
                "Con muchos nodos el círculo se satura. Conviene detectar antes las comunidades.",
            ],
            Radial => [
                "Coloca los nodos en anillos según una métrica o su distancia al nodo seleccionado.",
                "Para ver quién está en el centro o a cuántos pasos queda cada uno.",
                "Más cerca del centro, más valor o menos distancia.",
                "El ángulo no significa nada.",
            ],
            Hierarchical => [
                "Coloca los nodos por niveles siguiendo el sentido de las aristas.",
                "Para dependencias, organigramas y cadenas de suministro.",
                "Lo que está en un nivel depende o recibe de los anteriores.",
                "Los ciclos no tienen un orden claro y alguna arista irá hacia atrás.",
            ],
        }
    }

    fn en(self) -> Text {
        use Topic::*;
        match self {
            Degree => [
                "Counts the connections of each node. When edges have a direction, it separates incoming from outgoing.",
                "As a first look: who has the most relationships.",
                "Higher means more connections. Two edges between the same nodes count twice.",
                "It does not tell important relationships from trivial ones, nor look beyond direct neighbours.",
            ],
            Strength => [
                "Adds up the weights of each node's connections: amount moved, units shipped or whatever the weight means.",
                "When volume matters, not only the number of relationships.",
                "It uses the same units as the weight. High strength with few connections points to very large relationships.",
                "A single huge edge can dominate the result. Without a weight column it equals the degree.",
            ],
            PageRank => [
                "Spreads importance through the network: a node matters if it receives links from nodes that matter.",
                "To find influential nodes in directed networks: citations, payments, dependencies.",
                "All values add up to 1. Compare them with each other; a single number says little.",
                "It measures position in the network, not guilt or quality. Damping slightly changes the ranking.",
            ],
            Hits => [
                "Gives two scores: authority, for nodes linked by good hubs, and hub, for nodes pointing to good authorities.",
                "When there are two different roles, such as distributing and collecting.",
                "A node can be high in one score and low in the other. Each one adds up to 1.",
                "It tends to focus on the densest area and ignore the rest. Without direction, both scores are equal.",
            ],
            Betweenness => [
                "Measures how many shortest paths between other nodes go through each one.",
                "To locate go-betweens and bottlenecks.",
                "Higher means others depend more on it to reach each other. It can be high with few connections.",
                "It counts steps, not weights. Above 5,000 nodes it is estimated from a sample, adjustable in Parameters.",
            ],
            Harmonic => [
                "Measures how close each node is to the rest, adding up the inverse of the distances.",
                "To know from where the whole network is reached soonest.",
                "Higher means closer to the others. It works even if the network is split.",
                "It counts steps, not weights. Above 5,000 nodes it is estimated from a sample.",
            ],
            Eigenvector => [
                "A node scores high if its neighbours also score high.",
                "To see who is well connected, not just very connected.",
                "It is only useful to compare nodes. If ≈ appears, the calculation did not fully settle.",
                "In directed networks without cycles almost everything is zero: use Katz or PageRank.",
            ],
            Katz => [
                "Counts every walk that reaches a node, giving less value to longer ones.",
                "Like eigenvector, but for hierarchical networks or those without cycles.",
                "Compare nodes with each other. A small α looks only nearby; a large one, further away.",
                "If α is too large it does not converge and ≈ appears. Automatic mode picks a safe value.",
            ],
            KCore => [
                "Peels the network in layers, removing the least connected nodes first. The number is the last layer each one survives.",
                "To find the most compact core.",
                "A core-5 node has at least 5 neighbours that are also core 5 or higher.",
                "Many nodes share a value, so it is not good for fine ranking. It ignores direction and weights.",
            ],
            Clustering => [
                "Checks whether a node's neighbours are connected to each other and counts the triangles they form.",
                "To tell closed groups from nodes that join separate worlds.",
                "It goes from 0 to 1: at 1 all its neighbours know each other; at 0 none do.",
                "With few neighbours it easily jumps to 0 or 1. It ignores direction and weights.",
            ],
            Components => [
                "Splits the network into pieces with no connection between them. Strong ones also need a way there and back following direction.",
                "To know whether the network is a single piece and what is isolated.",
                "Nodes with the same number are in the same piece.",
                "A single edge is enough to join two pieces: it does not measure how solid the union is.",
            ],
            Topological => [
                "Sorts nodes so that every edge points forward.",
                "To plan tasks, builds or dependencies.",
                "Number 1 goes first. Everything a node needs has a lower number.",
                "It only exists without cycles; if there are any, they are shown. Several orders are usually valid and one is given.",
            ],
            CriticalPath => [
                "Finds the chain of consecutive edges with the largest sum of weights.",
                "In projects: if the weight is a duration, it is the sequence that sets the total deadline.",
                "A delay anywhere on that path delays the end.",
                "It does not allow cycles. It uses edge weights, not node data.",
            ],
            MinTree => [
                "Picks just enough edges to keep everything together with the smallest sum of weights.",
                "To design a cheap network or see the skeleton of a very dense one.",
                "The marked edges form the tree; the rest are redundant for connection.",
                "It ignores direction. With no alternatives left, losing one edge splits the network.",
            ],
            MaxTree => [
                "Picks just enough edges to keep everything together with the largest sum of weights.",
                "When the weight is intensity and you want to keep the strongest relationships.",
                "The marked edges are the strongest skeleton of the network.",
                "It ignores direction and may leave out strong edges that are not needed to connect.",
            ],
            Communities => [
                "Groups nodes that connect more among themselves than with the rest.",
                "To discover groups that are not written in the data.",
                "Q measures how clear the split is: above 0.3 there are usually clear groups. Higher resolution γ gives smaller groups.",
                "It always finds some group, even in networks without them. Group numbers have no meaning.",
            ],
            Path => [
                "Finds the route between two nodes with the lowest total cost, time, distance or weight, and the next best ones.",
                "To know how two nodes connect and which alternatives exist.",
                "The total uses the units of the chosen column. Alternatives go from best to worst.",
                "It ignores capacity. It does not allow negative values and follows edge direction.",
            ],
            MaxFlow => [
                "Calculates the most that can get from sources to targets without exceeding any edge's capacity.",
                "To know the limit of a network and what causes it.",
                "The minimum cut is the set of edges that limits the total: expanding others is useless.",
                "It ignores cost. Several splits usually give the same total and one is shown.",
            ],
            MinCost => [
                "Ships as much as possible from sources to targets while spending as little as possible.",
                "To plan supply when each route has its own cost and capacity.",
                "Total cost adds units times cost. A saturated edge is at its limit: a candidate for expansion.",
                "Cost per unit is fixed: discounts, fixed costs and waiting times are not considered.",
            ],
            Distance => [
                "Straight-line length over the Earth's surface between both ends of the edge.",
                "As an approximate cost when you lack the real distance by road, sea or air.",
                "It is in kilometres. It stays empty if either end has no location.",
                "The real route is always longer. If only the country is known, it is measured from a point that represents it.",
            ],
            Places => [
                "Looks up each node's city and country in a table included in the application.",
                "When the data says where something is but has no latitude and longitude.",
                "Precision tells whether the point is exact, the city centre or just the country.",
                "It does not guess: if several places share the name, or none is found, it is listed for you. Streets and small villages are not included.",
            ],
            Cycles => [
                "Finds routes that leave a node and come back to it following edge direction.",
                "To detect circular invoicing, cross-ownership or circular dependencies.",
                "Volume adds up the whole cycle; the bottleneck is its smallest edge, what could really go all the way round.",
                "A cycle does not prove fraud: many are normal activity. It does not check that dates are in order.",
            ],
            PassThrough => [
                "Finds nodes with many inputs and outputs where almost everything that comes in goes out again.",
                "To detect bridge accounts, such as those that split up money.",
                "Retention is the share that stays: 0 means everything that came in went out.",
                "A legitimate distributor or payment gateway behaves the same way. Context must be reviewed.",
            ],
            Brokers => [
                "Finds nodes that many paths go through and that also relate to several communities.",
                "To locate who connects groups that barely deal with each other.",
                "They are sorted by betweenness multiplied by participation.",
                "It depends on the detected communities: another resolution may change them.",
            ],
            Participation => [
                "Measures how spread a node's connections are among communities.",
                "To tell internal nodes from nodes that connect groups.",
                "0 means everything stays in one group; close to 1, that it is spread among many.",
                "It varies a lot with few connections. It depends on the detected communities.",
            ],
            Outliers => [
                "Compares each item's degree, strength and weights with what is usual in its own community.",
                "To find amounts or activity levels that do not fit their surroundings.",
                "Z tells how far from normal it is. From 3.5 it stands out; the sign says whether it is too much or too little.",
                "Unusual is not wrong. Communities with fewer than 8 members are not assessed.",
            ],
            Critical => [
                "Finds the nodes (cut vertices) and edges (bridges) whose loss splits the network.",
                "To locate single points of failure.",
                "Those that isolate more nodes come first.",
                "It only considers one failure at a time and whether a connection remains, not whether the capacity left is enough.",
            ],
            Removal => [
                "Temporarily removes nodes or edges and compares the network before and after.",
                "To answer \"what if this fails?\" without touching the data.",
                "Look at how many nodes are cut off from the main block and how much flow is lost.",
                "It is a snapshot: it does not simulate reactions or cascading failures.",
            ],
            Regional => [
                "Brings down every node in a country or within a radius in kilometres and repeats the supply plan.",
                "To measure dependence on an area facing a disaster, a closure or a sanction.",
                "Unmet demand is what used to arrive and no longer does. Cost may drop just because less is delivered.",
                "It assumes the whole area fails at once and nothing else changes. Nodes without a location do not fail.",
            ],
            Percolation => [
                "Removes nodes little by little, by importance or at random, and measures how much stays together.",
                "To compare resistance to a targeted attack with resistance to random failures.",
                "If the curve drops early, the network is fragile. R sums up the curve: from 0 to 0.5, higher is tougher.",
                "The removal order is set at the start and not recalculated. It only measures connection, not capacity.",
            ],
            Links => [
                "Finds unconnected pairs that, given the neighbours they share, look like pairs that are connected.",
                "To discover relationships that may be missing from the data.",
                "A higher score means more evidence. The shared neighbours explain each suggestion.",
                "It is a hint, not a verified fact. Evaluate the measures first: in some networks none works.",
            ],
            CommonNeighbors => [
                "Counts the neighbours two nodes share.",
                "When you want the easiest one to explain.",
                "It is a whole number: 5 means five shared neighbours.",
                "It favours highly connected nodes, which share neighbours with almost everyone.",
            ],
            Jaccard => [
                "Divides the shared neighbours by all the neighbours of both.",
                "To compare nodes of different sizes without rewarding the large ones.",
                "It goes from 0 to 1: at 1 they have exactly the same neighbours.",
                "With very few neighbours it gives high values by chance.",
            ],
            AdamicAdar => [
                "Adds up the shared neighbours, giving more value to those with few connections.",
                "A good starting point for almost any network.",
                "Sharing an unusual contact counts more than sharing one that knows everybody.",
                "It has no maximum: it is only useful for ranking, not as a percentage.",
            ],
            ResourceAllocation => [
                "Like Adamic-Adar, but takes much more value away from highly connected neighbours.",
                "In networks with a few huge nodes.",
                "Imagine each shared neighbour splits one unit among all its contacts: this is what arrives.",
                "It has no maximum. Highly connected contacts almost stop counting.",
            ],
            Cosine => [
                "Divides the shared neighbours by the geometric mean of each node's neighbours.",
                "Similar to Jaccard, more tolerant when one has many more neighbours than the other.",
                "It goes from 0 to 1: at 1 they have exactly the same neighbours.",
                "With very few neighbours it gives high values by chance.",
            ],
            Preferential => [
                "Multiplies the number of connections of both nodes.",
                "In networks where big attracts big.",
                "Higher the more connected both are, even if they share nothing.",
                "It ignores shared neighbours, so it explains little. Only the most connected nodes are tried.",
            ],
            Evaluation => [
                "Hides some edges that do exist, tries to recover them with each measure and counts the hits.",
                "Before trusting the likely links.",
                "An AUC of 0.5 is chance and 1 is perfect. Precision is the share of the top suggestions that were hidden edges.",
                "It measures recovery of what is known and guarantees nothing about the unknown. If it warns that none beats chance, do not use the suggestions.",
            ],
            Similar => [
                "Ranks the nodes that share the most neighbours with the chosen one.",
                "To find equivalents: alternative suppliers, accounts with the same pattern.",
                "The list shows the shared neighbours that explain each similarity.",
                "It is based on connections, not on the rest of the data. Similar does not mean related.",
            ],
            Duplicates => [
                "Finds nodes that could be the same entity because their names and neighbours look alike.",
                "When joining data from several sources or with hand-typed names.",
                "The score combines name and neighbours. Compare both nodes before deciding.",
                "It never merges by itself. Different companies can have almost the same name, and very different names may be missed.",
            ],
            ForceAtlas => [
                "Places nodes as if they repelled each other and edges were springs.",
                "The best general choice for medium and large networks.",
                "Groups that appear together are usually highly connected.",
                "Exact position, rotation and distance between far groups mean nothing.",
            ],
            Fruchterman => [
                "Places nodes using forces that seek similar distances between neighbours.",
                "For small networks you want evenly spread.",
                "Connected nodes end up close.",
                "It separates groups worse than ForceAtlas2. Exact position means nothing.",
            ],
            Circular => [
                "Places nodes in a circle, keeping those of the same community together.",
                "To see how much connection there is within and between groups.",
                "Lines crossing the centre join different groups.",
                "With many nodes the circle gets crowded. Detect communities first.",
            ],
            Radial => [
                "Places nodes on rings by a metric or by their distance to the selected node.",
                "To see who is at the centre or how many steps away each one is.",
                "Closer to the centre means a higher value or a shorter distance.",
                "The angle means nothing.",
            ],
            Hierarchical => [
                "Places nodes in levels following edge direction.",
                "For dependencies, organisation charts and supply chains.",
                "What is on a level depends on or receives from the previous ones.",
                "Cycles have no clear order, so some edges will point backwards.",
            ],
        }
    }
}

/// Botón «?» que despliega la ayuda.
pub fn button(ui: &mut Ui, topic: Topic, l: Lang, height: f32) {
    let hint = format!("{}: {}", l.t("Ayuda", "Help"), topic.title(l));
    ui.push_id(("help", topic as u8), |ui| {
        let r = Btn::icon(Icon::Help).height(height).hint(&hint).show(ui);
        Popup::from_toggle_button_response(&r)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| content(ui, topic, l));
    });
}

/// Título de sección con su ayuda a la derecha.
pub fn section(ui: &mut Ui, text: &str, topic: Topic, l: Lang) {
    ui.add_space(6.0);
    row(ui, topic, l, 18.0, |ui| heading(ui, text));
}

/// Contenido con el botón de ayuda a la derecha.
pub fn row<R>(
    ui: &mut Ui,
    topic: Topic,
    l: Lang,
    height: f32,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            button(ui, topic, l, height);
            ui.with_layout(Layout::left_to_right(Align::Center), add)
                .inner
        })
        .inner
    })
    .inner
}

fn content(ui: &mut Ui, topic: Topic, l: Lang) {
    let t = Tokens::of(ui);
    ui.set_width(310.0);
    ui.spacing_mut().item_spacing.y = 3.0;
    ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
        ui.label(RichText::new(topic.title(l)).font(theme::strong(14.0)));
        let titles = [
            l.t("Qué calcula", "What it does"),
            l.t("Cuándo usarlo", "When to use it"),
            l.t("Cómo leerlo", "How to read it"),
            l.t("Límites", "Limits"),
        ];
        for (k, v) in titles.into_iter().zip(topic.text(l)) {
            ui.add_space(4.0);
            heading(ui, k);
            ui.add(egui::Label::new(RichText::new(v).color(t.text)).wrap());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_topic_is_explained_in_both_languages() {
        for (i, k) in Topic::ALL.into_iter().enumerate() {
            assert_eq!(k as usize, i);
            let (es, en) = (k.text(Lang::Es), k.text(Lang::En));
            for (a, b) in es.iter().zip(&en) {
                assert!(a.ends_with('.') && b.ends_with('.'), "{k:?}");
                assert!(a.len() > 15 && b.len() > 15 && a != b, "{k:?}");
            }
        }
    }

    #[test]
    fn every_computed_column_has_help() {
        for m in metric::ALL {
            assert!(Topic::of_column(m).is_some(), "{m}");
        }
        assert!(Topic::of_column("country").is_none());
    }
}
